# K21 Development Bunker — ZimaOS Local Staging Install Runbook

> **Staging Only (`READY_FOR_PRODUCTION = false`, `H20 = NO-GO`).** Operator executes all ZimaOS commands manually. Agents never deploy to ZimaOS or publish to GHCR.

## 1. Verify Local AMD64 Staging Tarball

```bash
sha256sum -c target/release-evidence/k21-development-bunker/michi-micro-server-k21-main-dev-*.tar.sha256
```

## 2. Transfer & Load on ZimaOS Host (Manual Operator Action)

```bash
scp target/release-evidence/k21-development-bunker/michi-micro-server-k21-main-dev-*.tar <zimaos-user>@<zimaos-ip>:/tmp/
ssh <zimaos-user>@<zimaos-ip> 'docker load -i /tmp/michi-micro-server-k21-main-dev-*.tar'
```

## 3. Run Isolated Staging Container (Preserving Existing `/config`, `/music:ro`, `/cache:rw`)

- Keep existing production/previous container backup intact before switching.
- Mount `/music` read-only (`:ro`), `/cache` read-write (`:rw`), `/config` read-write (`:rw`) with valid `/config/tls.crt` and `/config/tls.key`.
- Verify strict TLS without `-k`:
  ```bash
  curl --fail --cacert /path/to/zimaos-ca.pem https://<zimaos-ip>:19443/api/v1/server/info
  ```
- Confirm `commit` matches the K21 final `main` HEAD SHA and `tls_ready: true`.

## 4. Physical Verification

Follow `docs/interop/k21/K21_H20_OPERATOR_CAPTURE_RUNBOOK.md` to capture correlated `michi_pairing_boundary` server logs and Android logcat before evaluating `H20` or `MS-PH10`.
