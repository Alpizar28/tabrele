# Contributing to TabRele

Thank you for helping build **TabRele** — open-source, local-first browser orchestration for AI agents.

## Getting Started

1. Install stable Rust (`1.89+`) with `rustfmt` and `clippy`.
2. Clone the repository and run the full check suite:

```bash
git clone https://github.com/Alpizar28/tabrele.git
cd tabrele
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

## Engineering Standards

- **Language:** All code, comments, documentation, commit messages, and issues must be in **English**.
- **Commits:** Follow [Conventional Commits](https://www.conventionalcommits.org/) (`feat:`, `fix:`, `docs:`, `refactor:`, `test:`, `chore:`, `ci:`).
- **Versioning:** TabRele follows [Semantic Versioning](https://semver.org/).
- **Formatting & Lints:** Every PR must pass `cargo fmt --all -- --check` and `cargo clippy --workspace --all-targets -- -D warnings`.
- **Tests:** Add unit tests for `tabrele-core` domain logic and integration tests using `MockAdapter` or isolated test environments.
- **No synthetic/real-data leaks:** Never commit personal paths, local machine usernames, browser profile data, cookies, tokens, or real account identifiers. Always use synthetic examples (`*.example.com`, `alice@example.org`).

## Pull Request Checklist

- [ ] Code builds cleanly with zero Clippy warnings (`-D warnings`).
- [ ] Formatting verified with `cargo fmt --all -- --check`.
- [ ] Unit and integration tests pass (`cargo test --workspace`).
- [ ] Documentation and `CHANGELOG.md` updated if public CLI/MCP/config behavior changed.
- [ ] Security invariants in [SECURITY.md](SECURITY.md) respected.
