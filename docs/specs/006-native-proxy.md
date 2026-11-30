# SDD-006 — 0.2.0 native proxy and diagnostics
Status: development draft; no release or runtime compatibility claim.
Baseline: ad2ebe07ce5f03806be6bb9b8e865b08ba1f3a58.
## Contract
- P0: keep TCP reachability separate from an explicit HTTP CONNECT/SOCKS5 TLS request, probe egress IP/country only on an explicit user action, no credentials or raw logs. Use fixed HTTPS endpoint, no redirect or direct fallback. Probe result is NOT application egress.
- P0: inspect only a launched process, compare proxy environment against requested settings, show socket observations without storing logs. PID reuse, helper processes, UDP, DNS and brief connections limit coverage.
- P1: label non-loopback sockets as suspected bypass, never infer a leak from missing samples. No silent blocking or global settings changes.
- P2: separate signed Network Extension system extension using NETransparentProxyProvider, source signing identity allowlist, explicit TCP CONNECT/SOCKS5 forwarding, scoped UDP policy (no silent direct fallback for selected flows), exclude proxy own traffic/loopback and preserve corporate network. Install/start/stop/uninstall with user approval, rollback to existing modes. No SIP/Gatekeeper bypass, no TLS MITM. Require Developer ID provisioning, entitlement and notarization before distribution.
## Acceptance
Local fake proxy fixtures: success, wrong protocol, refusal, timeout; TLS probe confirms exit country separately. Verify environment matching and socket classification with deterministic tests; verify PID identity and helper coverage on real Mac. P2 requires signed extension build, user approval, TCP and UDP tests, IPv4/v6 and DNS/QUIC leak tests, extension failure/rollback and unrelated app/enterprise DNS regression. Gemini: login, model list, conversation, restart and token refresh with TUN/system proxy off. Retain three original launch modes and schema 1.
## Rollback
Disable/uninstall extension via supported macOS APIs; use 0.1.0 or existing launch modes. No changes to existing proxy settings. Do not publish 0.2.0 stable until all gates pass.

## P0/P1 continuation (2026-11-29)
- CI: readiness fixtures must stub node, cargo and rustc; never consult the runner's rustup installation with a synthetic HOME. Assert timeout errors explicitly and retain all existing gates.
- P0: observe only the app launched in this session, with a backend-recorded PID and start identity, validated against the selected bundle. Observe same-user descendants from a process-table snapshot, with a 64-process cap; revalidate process identity before returning observations. Label detached helpers and races as coverage gaps.
- P0: distinguish requested environment match, not applicable (Chromium-only), and unverified; do not imply a matching environment proves routing. Only the selected proxy endpoint is positive evidence, other loopback is ambiguous; non-loopback TCP may be intentional bypass. No DNS lookup for monitoring or raw environment output.
- P1: opt-in single-app sampling every 3 seconds after the previous request finishes; no concurrent samples. Stop on error, launch/config change, navigation or explicit stop. Latest snapshot only, in memory, no history or telemetry. No sample is not proof of safety.
- Acceptance: deterministic process-table, descendant and socket classification tests, then full CI and physical Mac tests (Gemini/ChatGPT/Antigravity). No signed extension or transparent interception in this round.

## Internal preview 0.2.0-preview.1
- Retain schema 1, bundle identifier and original launch modes. Align package, Rust and Tauri versions; no migration or automatic updates.
- Use loopback-only TLS origin and fake HTTP CONNECT/SOCKS5 proxies with ephemeral test CA; verify successful trace, refused connection, stalled handshake and explicit no-direct-fallback behavior. Never disable TLS validation or change the production endpoint.
- Build only an opt-in Apple Silicon Actions artifact (DMG, app ZIP, SHA256SUMS and provenance); no public Release, tag or main merge. Validate version, architectures and disk image; physical smoke tests remain required.
