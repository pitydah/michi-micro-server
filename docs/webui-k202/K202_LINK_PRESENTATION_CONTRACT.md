# WUI-K20.2 Michi Link Presentation Contract

## Scope

This contract governs presentation-layer behavior in `#page-michilink` and `#stab-devices` (`08-link.js`, `11-sync-handoff.js`, `04-shell-lifecycle.js`, `index.html`, `08-device-service-panels.css`). It introduces zero wire, schema, cryptographic, or backend protocol modifications.

## Non-Negotiable Presentation Invariants

1. **Method Guidance Without Dropping Active Work (P38):**
   - `#qh-link-method-home` (recommended) and `#qh-link-method-pin` (alternative) operate as a W3C APG ARIA `tablist` with keyboard navigation (`ArrowLeft`, `ArrowRight`, `Home`, `End`) and roving `tabindex`.
   - `#qh-link-pending-summary` remains visible above the tabs whenever pending Home enrollment approvals OR active PIN sessions exist, regardless of the active tab.
   - Any panel with active items receives `data-qh-has-active="true"` and cannot be hidden by tab selection.

2. **Honest TLS & Trust Diagnostics (P37 / P51):**
   - Self-signed, self-issued, or incomplete TLS chains display a warning banner (`pairing-banner--warn`), never an unqualified green ready banner.
   - Explicit trust-root verification (`verified_with_explicit_trust_roots`) is distinguished from `verification_failed` and `unknown`.
   - Diagnostic banners never duplicate the full server URL already rendered in `#server-url-input`.

3. **Separate Trust Authorities (P41 / P50):**
   - Legacy QR pairing (`#qr-pairing-panel`) lives collapsed inside `<details id="qh-legacy-compat-details">` in Area 3 with explicit `"LEGACY · NO HOME / NO AIRCAT"` copy.
   - Invoking `generateQR()` automatically opens `#qh-legacy-compat-details` so status, countdown, and QR remain visible.

4. **Local Server vs External Devices (P52 / P53 / P54 / P55):**
   - Both `#michilink-home-roster-list` and `#home-roster-list` share identical `.qh-roster-card` layout, Fluent device-type icons (`fluent-server`, `fluent-phone`, `fluent-desktop`, `fluent-devices`), and `.qh-roster-badges` placement before `<details>`.
   - The local server entry carries `data-qh-local-server="true"` and is excluded from `data-qh-external-count` and from UI revocation buttons.
   - When only the local server exists (`externalDevices.length === 0`), the UI renders an explicit no-external-devices notice rather than implying an external phone is paired.
   - Empty revocation delivery outboxes (`outbox.length === 0`) collapse inside `<details class="qh-revocation-summary">`; failed/pending outbox tasks render openly with scoped retry actions.
   - Outbox read failure displays `qh.device.outbox_unknown` (never empty or synchronized).
