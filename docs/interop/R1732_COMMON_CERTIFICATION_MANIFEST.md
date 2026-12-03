# Michi R1.7.3.2 — Common Cross-Repository Certification Manifest (`main` Integrated)

- **Server Status:** `MAIN_INTEGRATED_CI_PASS` · `FROZEN_MAIN_CANDIDATE` · `READY_FOR_MOBILE_CERTIFICATION`
- **Publication Status:** `PUBLICATION_WORKFLOW_DISABLED_PENDING_OPERATOR_AUTHORIZATION`
- **Mobile Cross-Certification Status:** `AWAITING_OPENCODE_EXECUTION` (unblocks `BLOCKED_WAITING_SERVER_FREEZE`)
- **Physical ZimaOS + Android LAN Status:** `PHYSICAL_VALIDATION_NOT_RUN`

---

## 1. Cross-Repository Authoritative References

| Repository | Role | Branch | Authoritative SHA | CI Evidence |
|---|---|---|---|---|
| `pitydah/michi-micro-server` | Server (Frozen Build) | `main` | `3511ecbdececd58ef68d1035aa75838cf807d1dd` | Run [`47003289233`](https://github.com/pitydah/michi-micro-server/actions/runs/47003289233) (**23/23 PASS**) |
| `pitydah/michi-music-mobile` | Client (Read-Only) | `master` | `043a5178f58c4cd8db5724ccfbc8cb1fed979302` (PR #33 merge `16f2d63b7a48b1b1d8d5d92e51560c3160439f8a`, APK 868) | Run `46989433109` (9/9 PASS) |
| `pitydah/michi-link` | Contract (Read-Only) | pinned submodule | `c21692c8a47e6d141df8d3a26fed619a1cc531ff` (`v1+r1.7.2+ml006-locked`) | Verified in `ci-stream-contract` |

---

## 2. Artifact & Evidence Distinction

1. **Historical Functional Freeze (`d8b9aaafa6`):** Preserved intact (`0e2cdc674e7f3bf28f70ef9363443fd4f8f7fe8ed44f75630cbe00c3f6d10754`) as recovery reference.
2. **Integrated Interop Branch (`d7f7c54432`):** Preserved intact (`93356a0ddf24f1d9c14c870febecd859b544cd04b63e1a168f52f7f9a69a60eb`) after PR #27 merge.
3. **Definitive `main` Canonical Build (`3511ecbdec`):** `michi-micro-server:r1.7.3.2-3511ecbdec` (`image_id` `sha256:4e94e8ae283196d1f91723fa8159ea943b3b4c48cdd4dad9fbd0c9cba183efc3`, tarball SHA-256 `8ad03bf5ef41d528f9736dd663736ec9577609d5c725d9bfcaf55e2b0fd85671`), certified 100% by Freeze Guard v2.1.
4. **Documentation Reconciliation Commit:** Modifies strictly `docs/interop/*` after build `3511ecbdec` and changes zero binary/Docker/script inputs.
5. **Certification Boundaries:** Server + contract certification (`3511ecbdec`) is PASS; Mobile client certification against `3511ecbdec` awaits OpenCode execution; physical ZimaOS (`192.168.31.69`) + physical Android validation is `PHYSICAL_VALIDATION_NOT_RUN`.
