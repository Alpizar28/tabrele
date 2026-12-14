# Security Policy

## Supported Versions

TabRele is currently in pre-`0.1.0` active development (`M0`). Security fixes target the `main`
branch and upcoming `v0.1.x` releases.

## Core Security & Privacy Invariants

TabRele is local-first by design and enforces the following non-negotiable invariants:

1. **No external telemetry or mandatory cloud dependencies.** All orchestration state lives locally.
2. **Never close or hijack personal tabs.** `UserPersonal` tabs are strictly protected from agent
   inspection, reuse, eviction, and closure. `UserLent` tabs may be released, never closed by agents.
3. **Never extract or publish cookies, credentials, or auth tokens.**
4. **Never silently modify existing Chrome configurations.**
5. **Loopback-only local control plane.** `tabreled` rejects non-loopback `bind_host` values and
   enforces Bearer token authentication on IPC endpoints.
6. **Per-profile policies (`allow`, `read-only`, `confirm`, `deny`).**
7. **Prompt-injection defense.** Web page content, DOM text, and page-supplied tool schemas are
   treated as untrusted data. See [docs/security/threat-model.md](docs/security/threat-model.md).

## Reporting a Vulnerability

Please **do not** open a public GitHub issue for security vulnerabilities.

Instead, report vulnerabilities privately via GitHub Security Advisories:
`https://github.com/Alpizar28/tabrele/security/advisories/new`

Include:
- Affected component (`tabrele-core`, `tabreled`, `tabrele-mcp`, `tabrele`, or adapter)
- Reproduction steps or proof of concept
- Impact assessment and suggested remediation (if known)

We aim to acknowledge reports within 72 hours and coordinate a fix before public disclosure.
