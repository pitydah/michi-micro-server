# Proposal — Decoupling Main CI from External ZimaOS GHCR Publication (Fase L)

> **Status:** Documentary proposal only. **NOT implemented or merged in R1.7.3.2.**
> `.github/workflows/publish-zima.yml` (`id: 340784730`) remains `disabled_manually` (`PUBLICATION_WORKFLOW_DISABLED_PENDING_OPERATOR_AUTHORIZATION`) until explicit operator approval.

---

## 1. Problem Statement

Currently, `.github/workflows/publish-zima.yml` triggers automatically via:

```yaml
on:
  workflow_run:
    workflows: ["CI"]
    types: [completed]
    branches: [main]
```

Any green merge to `main` automatically runs `docker/build-push-action@v6` (`push: true`), publishing `ghcr.io/pitydah/michi-micro-server:r3.1-zima-<SHA>` and overwriting the mutable tag `ghcr.io/pitydah/michi-micro-server:r3.1-zima` without an explicit release decision, cross-repo Mobile certification gate, or physical ZimaOS sign-off.

---

## 2. Recommended Target Architecture

1. **Automatic CI on `main` (Unchanged):**
   - `.github/workflows/ci.yml` continues running all 23 technical jobs automatically on every PR and push to `main`, with `release-ghcr`, `ci-ghcr-public-release`, and `release-github` strictly skipped unless an explicit signed/authorized release tag is pushed.
2. **Explicit Publication Workflow (`workflow_dispatch` only):**
   - Remove the `workflow_run` trigger from `publish-zima.yml` so merging into `main` NEVER causes an unapproved external registry push.
   - Require `workflow_dispatch` inputs:
     - `target_sha` (required 40-char commit SHA on `main`)
     - `update_mutable_tag` (`boolean`, default `false`)
     - `release_channel` (e.g., `rc-candidate` | `zima-stable`)
     - `reason` (short audit justification)
   - Protect execution behind a GitHub Actions **Environment** (e.g., `ghcr-release`) with required reviewer approval.
3. **Pre-Publish Verification Gates Inside the Workflow:**
   - Assert `target_sha` is an ancestor of `origin/main` (`git merge-base --is-ancestor`).
   - Query GitHub Actions API to confirm a completed `CI` run with `conclusion == success` and `23/23` technical jobs passed for the exact `target_sha`.
   - Verify `vendor/michi-link` pin and `Cargo.lock` integrity.
4. **Immutable-First Tagging & Controlled Mutable Promotion:**
   - Always publish immutable SHA-pinned tags first (`r1.7.3.2-<SHORT_SHA>` / `sha-<SHORT_SHA>`) and record OCI manifest index digest + SBOM/provenance attestation.
   - Promote mutable tags (`r3.1-zima`, `latest`) ONLY when `update_mutable_tag == true`, using `docker buildx imagetools create` against the already-verified immutable digest (zero rebuild drift!).
5. **Traceability & Rollback Protection:**
   - Emit a release ledger artifact recording `previous_mutable_digest`, `new_mutable_digest`, `target_sha`, `ci_run_id`, and triggering actor.
   - Never delete prior immutable tags so ZimaOS operators can always pin or roll back deterministically by digest or immutable SHA tag.
