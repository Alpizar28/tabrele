# Changelog

All notable changes to TabRele will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/).

## [Unreleased]

### Added (M0 — Research, Validation & Architecture)

- Validated upstream `anomalyco/browse` (`v0.4.0`, commit `196ff200874e29f9b571d7ccef8b7d2e37bea760`) as the underlying browser relay via isolated live experiments and source audit.
- Scaffolded modular Rust workspace (`tabrele-core`, `tabrele-browser-adapters`, `tabreled`, `tabrele-mcp`, `tabrele` CLI).
- Implemented core orchestration domain logic in `tabrele-core`:
  - Persistent profile registry with natural-language profile resolution and preferred-default auto-restore on reconnect.
  - Deterministic domain-to-profile router with conflict detection.
  - `TabPool` with per-agent/global tab quotas, same-agent tab reuse, concurrent agent isolation, and strict `UserPersonal`/`UserLent` tab protection.
  - Declarative `tabrele.toml` parser and validator enforcing loopback-only control-plane binding.
- Added `MockAdapter` and pinned `BrowseAdapter` contract in `tabrele-browser-adapters`.
- Added SQLite schema initialization (`rusqlite` bundled) in `tabreled` and `rmcp` MCP server scaffold in `tabrele-mcp`.
- Added architecture docs, ADRs `0001`–`0003`, STRIDE threat model, Agent Skill (`skills/tabrele/SKILL.md`), visual SVG branding, synthetic examples, and GitHub Actions CI.
