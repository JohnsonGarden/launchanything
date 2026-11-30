# ADR — macOS application routing without a personal Developer ID
Date: 2026-11-29 · Proposed / P1 feasibility research, not validated on device.

## Decision
Keep LaunchAnything's existing application-launch modes and build local read-only diagnostics. Do not implement an unsigned transparent interception layer or modify system network state. For personal use, evaluate a separately installed, publisher-signed ProxyBridge with its own explicit user approval and routing rules. LaunchAnything does not install it, control it, borrow its signing identity or claim its compatibility.

## Alternatives
- Native NETransparentProxyProvider: intended long-term P2 architecture; requires matching Apple team identity, Network Extension entitlements and provisioning, signed app/extension and approval. Not solved by ad-hoc signing. See Apple TN3134, System Extensions and Network Extension entitlement documentation.
- ProxyBridge: existing macOS client uses Network Extension. Its macOS source build still requires an Apple Developer account. An official prebuilt signed release, if its signature and distribution are verified locally, can be independently installed without the user owning a developer certificate. Verify actual publisher, extension status and current release behavior. No dependency vendoring.
- PF/UID redirection: privileged, coarse user/group identity rather than reliable application identity, potential conflicts with enterprise DNS and other OS rules; Apple TN3165 explicitly says PF is not a supported API. Rejected as an automatic application feature.
- Environment/Chromium flags: existing non-privileged mechanism; only works for apps that honor them. Do not claim complete interception or alter system security.

## Local acceptance (no proxy or network settings changed by LaunchAnything)
1. Record macOS version, LaunchAnything commit, proxy type/port and whether TUN/system proxy are off. Verify normal corporate/local DNS remains available.
2. Confirm the proxy TLS exit probe with explicit user consent, then launch the target app and enable the monitor. Exercise login, model list, conversation, restart and token refresh for Gemini; exercise a new conversation for ChatGPT and Antigravity.
3. Compare same-user PID/connection samples with the proxy client's own traffic evidence. No TCP samples, unknown endpoints or unmatched environment do not prove clean routing; detached helpers, QUIC/UDP, DNS and short flows may be missed.
4. If testing ProxyBridge, independently verify official release/signature using macOS tooling, approve the extension in System Settings, select only the target app and its relevant helper identifiers in its UI, then repeat step 2; check unrelated applications and corporate DNS. Do not disable SIP or Gatekeeper. Stop on signature/approval failure.
5. Record actual routing outcome and any uncovered flows; revert through the external tool's own controls if required. No stable release claim until physical acceptance.

## Sources
- Apple TN3134: https://developer.apple.com/documentation/technotes/tn3134-network-extension-provider-deployment
- Apple Network Extension entitlement: https://developer.apple.com/documentation/bundleresources/entitlements/com.apple.developer.networking.networkextension
- Apple System Extensions: https://developer.apple.com/documentation/systemextensions
- Apple TN3165: https://developer.apple.com/documentation/technotes/tn3165-packet-filter-is-not-api
- ProxyBridge macOS source build: https://github.com/InterceptSuite/ProxyBridge/blob/master/MacOS/README.md
- ProxyBridge architecture: https://proxybridge.interceptsuite.com/docs/macos-how-it-works/
