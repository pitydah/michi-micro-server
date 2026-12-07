# K21 Development Bunker — Rollback Runbook

## 1. Git Rollback (Non-Destructive)

Private full backup bundle created prior to touching `main`:
- Path: `/home/cristian/.local/backups/michi-micro-server-pre-k21-20261206T215653Z.bundle`
- SHA-256: `c106d240fdf1f9b01d54a5f2b9319ea23065334c26aee0bb7293a3a2d1759548`
- Pre-merge `main`: `05f1835d93ebeb7bda481c3ea10604eb9c350f5f`
- Post-PR #31 merged `main`: `cb5919fd4d92d3fc76cd1708ef105d02c050fbd3`
- Consolidated `main`: `a8aab73c6a2ce99dc64b70ee0b947fe98fb0624a`

Never force-push `main`. If a regression is discovered on `main`, revert only the offending commit(s) via non-destructive `git revert <SHA>`, pass CI, and integrate cleanly.

## 2. ZimaOS Container Rollback

1. Stop the K21 staging container without deleting `/config`, `/music`, or `/cache`.
2. Restart the previously verified image tag (e.g. `michi-micro-server:wui-k201-stage-9e9ca6a155` or `michi-micro-server:r1.7.3.2-3511ecbdec`).
3. Verify `/api/v1/server/info` with strict `--cacert` (never `-k`) and confirm SQLite schema compatibility (K21 introduced zero new DB migrations; schema stays at version 55).
