use criterion::{BenchmarkId, Criterion, criterion_group, criterion_main};
use std::hint::black_box;
use tabrele_core::{
    ConnectionState, DomainRouter, DomainRule, ManagedTab, ProfileAlias, ProfilePolicy,
    ProfileRegistry, ProfileSpec, TabOwner, TabPool, TabQuotaConfig, TabState, redact_sensitive,
    wrap_untrusted_web_content,
};

fn build_registry(n: usize) -> ProfileRegistry {
    let mut reg = ProfileRegistry::new(false);
    for i in 0..n {
        let alias = ProfileAlias::new(format!("profile-{i}")).unwrap();
        reg.register(ProfileSpec {
            id: format!("id-{i}"),
            alias: alias.clone(),
            display_name: format!("Chrome Profile {i}"),
            description: format!("Workspace environment {i} for docs and email"),
            tags: vec![format!("tag{i}"), "email".to_string(), "docs".to_string()],
            adapter_browser_id: Some(format!("chrome-{i}")),
            policy: ProfilePolicy::Allow,
            preferred: i == 0,
        });
        let _ = reg.set_connection(&alias, ConnectionState::Connected, Some(100));
    }
    reg
}

fn bench_routing_and_profiles(c: &mut Criterion) {
    let reg = build_registry(12);
    let mut rules = Vec::new();
    for i in 0..50 {
        rules.push(DomainRule {
            pattern: format!("*.service{i}.example.com"),
            profile: ProfileAlias::new(format!("profile-{}", i % 12)).unwrap(),
        });
    }
    let router = DomainRouter::new(rules).unwrap();
    let default = ProfileAlias::new("profile-0").unwrap();

    c.bench_function("domain_router_resolve_50_rules", |b| {
        b.iter(|| {
            router
                .resolve(
                    black_box("https://app.service27.example.com/dashboard"),
                    None,
                    Some(&default),
                )
                .unwrap()
        })
    });

    c.bench_function("profile_nl_resolve_12_profiles", |b| {
        b.iter(|| reg.resolve_deterministic(black_box("profile-3 email docs")))
    });
}

fn bench_tab_pool_scaling(c: &mut Criterion) {
    let mut group = c.benchmark_group("tab_pool_plan_acquire");
    let prof = ProfileAlias::new("work").unwrap();
    for n in [10usize, 50, 200] {
        group.bench_with_input(BenchmarkId::from_parameter(n), &n, |b, &size| {
            let mut pool = TabPool::new(TabQuotaConfig {
                max_tabs_per_agent: size + 10,
                max_tabs_global: size + 50,
                ..Default::default()
            });
            for i in 0..size {
                pool.upsert(ManagedTab {
                    id: format!("tab-{i}"),
                    profile: prof.clone(),
                    url: format!("https://svc{i}.example.com/"),
                    origin: format!("svc{i}.example.com"),
                    title: "Bench".to_string(),
                    owner: TabOwner::Agent {
                        agent_id: format!("agent-{}", i % 4),
                        session_id: None,
                    },
                    state: TabState::Idle,
                    pinned_keep_open: false,
                    form_dirty: false,
                    pending_operation: false,
                    group_label: None,
                    lease_expires_epoch_secs: Some(9999),
                    last_used_epoch_secs: i as u64,
                });
            }
            b.iter(|| {
                let mut local = pool.clone();
                local
                    .plan_acquire(
                        black_box("agent-0"),
                        None,
                        &prof,
                        black_box("https://svc0.example.com/next"),
                        1000,
                    )
                    .unwrap()
            })
        });
    }
    group.finish();
}

fn bench_security_helpers(c: &mut Criterion) {
    let sample_log = "2026-12-13 Authorization: Bearer tok1234567890 cookie: sid=abc password=xyz";
    let sample_web = "Heading\n".repeat(400);
    c.bench_function("redact_sensitive", |b| {
        b.iter(|| redact_sensitive(black_box(sample_log)))
    });
    c.bench_function("wrap_untrusted_web_content", |b| {
        b.iter(|| wrap_untrusted_web_content(black_box(&sample_web), 4096))
    });
}

criterion_group!(
    benches,
    bench_routing_and_profiles,
    bench_tab_pool_scaling,
    bench_security_helpers
);
criterion_main!(benches);
