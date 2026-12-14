use tabrele_browser_adapters::MockAdapter;
use tabrele_core::{
    AcquireOutcome, AdapterProfile, AdapterTab, BrowserAdapter, ConnectionState, DomainRouter,
    DomainRule, ManagedTab, OpenTabRequest, ProfileAlias, ProfilePolicy, ProfileRegistry,
    ProfileSpec, TabOwner, TabPool, TabQuotaConfig, TabReleError, TabState,
};

fn profile_spec(alias: &str, tags: &[&str], policy: ProfilePolicy, preferred: bool) -> ProfileSpec {
    ProfileSpec {
        id: format!("id-{alias}"),
        alias: ProfileAlias::new(alias).unwrap(),
        display_name: format!("{alias} Profile"),
        description: format!("Synthetic {alias} browser profile"),
        tags: tags.iter().map(|t| (*t).to_string()).collect(),
        adapter_browser_id: Some(format!("chrome-{alias}")),
        policy,
        preferred,
    }
}

#[tokio::test]
async fn full_multi_profile_routing_quotas_and_personal_protection() {
    let adapter = MockAdapter::new();
    adapter
        .upsert_profile(AdapterProfile {
            browser_id: "chrome-work".to_string(),
            display_name: "Work".to_string(),
            connection: ConnectionState::Connected,
        })
        .await;
    adapter
        .upsert_profile(AdapterProfile {
            browser_id: "chrome-research".to_string(),
            display_name: "Research".to_string(),
            connection: ConnectionState::Connected,
        })
        .await;
    adapter
        .seed_tab(AdapterTab {
            tab_id: "user-personal-1".to_string(),
            browser_id: "chrome-work".to_string(),
            url: "https://private.example.com".to_string(),
            title: "User Personal Tab".to_string(),
            owner: TabOwner::UserPersonal,
        })
        .await;

    let work = ProfileAlias::new("work").unwrap();
    let research = ProfileAlias::new("research").unwrap();

    let mut registry = ProfileRegistry::new(true);
    registry.register(profile_spec(
        "work",
        &["email", "jira"],
        ProfilePolicy::Allow,
        true,
    ));
    registry.register(profile_spec(
        "research",
        &["docs", "papers"],
        ProfilePolicy::Allow,
        false,
    ));
    registry
        .set_connection(&work, ConnectionState::Connected, Some(1))
        .unwrap();
    registry
        .set_connection(&research, ConnectionState::Connected, Some(1))
        .unwrap();

    let router = DomainRouter::new(vec![DomainRule {
        pattern: "docs.example.org".to_string(),
        profile: research.clone(),
    }])
    .unwrap();
    let default_now = registry.resolve_default().unwrap().spec.alias.clone();
    let route = router
        .resolve("https://docs.example.org/spec", None, Some(&default_now))
        .unwrap();
    assert_eq!(route.profile, research);

    registry
        .set_connection(&work, ConnectionState::Disconnected, Some(2))
        .unwrap();
    assert_eq!(registry.resolve_default().unwrap().spec.alias, research);
    registry
        .set_connection(&work, ConnectionState::Connected, Some(3))
        .unwrap();
    assert_eq!(registry.resolve_default().unwrap().spec.alias, work);

    let mut pool = TabPool::new(TabQuotaConfig::default());
    pool.upsert(ManagedTab {
        id: "user-personal-1".to_string(),
        profile: work.clone(),
        url: "https://private.example.com".to_string(),
        origin: "private.example.com".to_string(),
        title: "User Personal Tab".to_string(),
        owner: TabOwner::UserPersonal,
        state: TabState::Idle,
        pinned_keep_open: false,
        form_dirty: false,
        pending_operation: false,
        group_label: None,
        lease_expires_epoch_secs: None,
        last_used_epoch_secs: 1,
    });

    let outcome = pool
        .plan_acquire(
            "opencode",
            Some("s1"),
            &work,
            "https://app.example.com/home",
            10,
        )
        .unwrap();
    assert!(matches!(outcome, AcquireOutcome::OpenNew { .. }));

    let opened = adapter
        .open_tab(OpenTabRequest {
            browser_id: "chrome-work".to_string(),
            url: "https://app.example.com/home".to_string(),
            background: true,
            group_label: Some("tabrele:opencode".to_string()),
            read_only: false,
        })
        .await
        .unwrap();

    pool.upsert(ManagedTab {
        id: opened.tab_id.clone(),
        profile: work.clone(),
        url: opened.url.clone(),
        origin: "app.example.com".to_string(),
        title: opened.title.clone(),
        owner: TabOwner::Agent {
            agent_id: "opencode".to_string(),
            session_id: Some("s1".to_string()),
        },
        state: TabState::Idle,
        pinned_keep_open: false,
        form_dirty: false,
        pending_operation: false,
        group_label: Some("tabrele:opencode".to_string()),
        lease_expires_epoch_secs: Some(1810),
        last_used_epoch_secs: 10,
    });

    let codex_outcome = pool
        .plan_acquire(
            "codex",
            Some("s2"),
            &work,
            "https://app.example.com/other",
            11,
        )
        .unwrap();
    assert!(matches!(codex_outcome, AcquireOutcome::OpenNew { .. }));
    assert!(matches!(
        pool.authorize_close("codex", Some("s2"), &opened.tab_id),
        Err(TabReleError::TabNotOwnedByAgent { .. })
    ));

    let reuse = pool
        .plan_acquire(
            "opencode",
            Some("s1"),
            &work,
            "https://app.example.com/settings",
            12,
        )
        .unwrap();
    assert_eq!(
        reuse,
        AcquireOutcome::Reused {
            tab_id: opened.tab_id.clone()
        }
    );

    assert!(matches!(
        pool.authorize_close("opencode", Some("s1"), "user-personal-1"),
        Err(TabReleError::PersonalTabProtected { .. })
    ));
    assert!(matches!(
        adapter.close_tab("user-personal-1").await,
        Err(TabReleError::PersonalTabProtected { .. })
    ));
}
