# ADR-0002: Defer Custom Browser Extension Directory in M0–M1

- **Status:** Accepted
- **Date:** 2026-12-13
- **Deciders:** TabRele Maintainers

## Context

The initial repository blueprint proposed an `extension/` directory alongside the Rust crates. Our technical validation of `anomalyco/browse v0.4.0` confirmed that Browse already ships a signed, MIT-licensed Manifest V3 extension implementing `chrome.debugger` multiplexing, collapsed tab groups, toolbar tab-lending (`Owner::User`), and handoff cards.

## Decision

We **omit `extension/`** in M0–M1 rather than creating an empty placeholder module or prematurely duplicating Browse's MV3 extension.

A dedicated `extension/` crate/package will only be introduced under a future ADR if TabRele requires extension-side capabilities that cannot be achieved through `BrowseAdapter` or a guarded CDP bridge—for example, native browser-side profile metadata tags not exposed by Browse's `hello` handshake.

## Consequences

- **Positive:** Keeps the repository honest and free of dead/empty directories.
- **Positive:** Users can rely on the existing MIT-licensed Chrome Web Store / unpacked extension during early milestones.
- **Reversibility:** High — `BrowserAdapter` isolates the control plane from whether the backend uses Browse's extension, a TabRele MV3 extension, or direct CDP/BiDi.
