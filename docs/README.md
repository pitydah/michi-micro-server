# Michi Micro Server Documentation

This directory separates current product documentation from engineering
evidence and historical workstream records.

## Start here

- [README](../README.md) — product overview, capabilities, installation and status.
- [README.es](../README.es.md) — versión en español.
- [CHANGELOG](../CHANGELOG.md) — release history and unreleased changes.
- [Project status](PROJECT_STATUS.md) — current release truth, maturity and blockers.
- [Roadmap](ROADMAP.md) — canonical capability matrix and next work.

## User and deployment guide

- [Screenshots](screenshots/README.md) — real WebUI captures and provenance.
- [CasaOS / ZimaOS](CASAOS_ZIMAOS.md) — store packaging and deployment notes.
- [Ecosystem installation runbook](MICHI_ECOSYSTEM_INSTALLATION_RUNBOOK.md) — broader deployment checklist.
- [AirCat runbook](AIRCAT_RUNBOOK.md) — transfer operations and troubleshooting.
- [Home Assistant](HOME_ASSISTANT.md) — MQTT integration.
- [OpenSubsonic compatibility](opensubsonic-compat.md) — deliberate JSON subset.

## Architecture and internals

- [Architecture](ARCHITECTURE.md) — crates, layers, state authorities, concurrency and data flows.
- [Architecture boundaries](ARCHITECTURE_BOUNDARIES.md) — dependency direction and extraction boundaries.
- [State authority](STATE_AUTHORITY.md) — playback, queue and session ownership.
- [Distributed playback](DISTRIBUTED_PLAYBACK_BIBLE.md) — Perch, PawPass, TailSync and receiver integration.
- [Autonomous playback](AUTONOMOUS_PLAYBACK.md) — server-side playback projection.
- [Metadata](METADATA.md) — tag and artwork handling.
- [Machine contracts](MICHI_LINK.md) — Link contract and capability gating.

## API and integration

- [API reference](API.md) — `/api/v1`, legacy routes, auth, pagination and errors.
- [Client integration spec](CLIENT_INTEGRATION_SPEC.md) — client implementation guidance.
- [Michi Link compatibility](MICHI_LINK_COMPATIBILITY.md) — compatibility notes.
- [Michi Link micro beta](MICHI_LINK_MICRO_BETA.md) — beta integration notes.
- [Cross-repo integration](CROSS_REPO_INTEGRATION.md) — ecosystem interfaces.

## Engineering evidence and historical records

These documents are retained for traceability. They may describe completed,
superseded or in-progress workstreams and are not current product claims unless a
current document links to them.

- `docs/k22-r3/` — K22-R3 certification and corrective evidence.
- `docs/k22-r4/` — K22-R4 convergence, WebUI, security, scale and lab evidence.
- `docs/k22-r4/R4_CONTRACT_BUNDLE/` — contract bundle snapshots.
- `docs/interop/` — R1.7.x interoperability, delivery and deployment records.
- `docs/webui-k19/`, `docs/webui-k20/`, `docs/webui-k201/`, `docs/webui-k202/` — WebUI workstream evidence.
- `docs/V1_*`, `docs/IMPLEMENTATION_EVIDENCE.md`, `docs/MASTER_IMPLEMENTATION_CHECKLIST.md` — historical closure records.
- `docs/ANDROID_INTEROP_READINESS_*.md` — Android readiness reports.
- `docs/ESP32_HARDWARE_GATE.md` — physical hardware gate notes.
- `docs/MICHI_ECOSYSTEM_COMPATIBILITY_MATRIX.md` — historical R1.7.2 ecosystem matrix; not current adoption status.

## Documentation conventions

1. **Current product docs** use the present tense and state limitations
   explicitly. They must not present a lab result as hardware certification or a
   merged PR as a published release.
2. **Generated matrices** are delimited by
   `<!-- BEGIN GENERATED V1 FEATURE MATRIX -->` and
   `<!-- END GENERATED V1 FEATURE MATRIX -->`. Edit
   `spec/v1/product-truth.json`, then run
   `python3 scripts/generate_product_truth.py`.
3. **Screenshots** must be real captures from a running instance with demo data.
   Do not use mockups or generated UI images. See
   [screenshots/README.md](screenshots/README.md).
4. **Secrets** — never include tokens, pairing PINs, private keys, database URLs
   with credentials or personal library paths in documentation or screenshots.
5. **Internal workstream IDs** (R1.7.3.2, K22-R3, K22-R4) belong in engineering
   evidence, not in the product pitch or release version.
6. **API examples** must match the registered router. If a path is not in
   `crates/michi-api/src/lib.rs`, it is not part of the API.
