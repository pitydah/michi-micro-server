# ADR MS-PH02: Explicit Additive Capability Negotiation for Conventional PIN Pairing (`SB-01`)

- **Estado:** `PROPOSED_ADDITIVE_PENDING_INTERREPO_APPROVAL` (`BLOCKED_CONTRACT` para activación wire unilateral)
- **Contrato base congelado:** `v1+r1.7.2+ml006-locked` (`vendor/michi-link @ c21692c8a47e6d141df8d3a26fed619a1cc531ff`)
- **Referencia Mobile:** `pitydah/michi-music-mobile` rama `fix/r1732-physical-pairing-recovery` (`6f420628`), `R1732_PHYSICAL_PAIRING_SERVER_BACKLOG.md` (`SB-01`), `ServerInfoDto.kt`, `ServerPinCapabilityPolicy.kt`.

## 1. Hallazgo contrastado en código real
- `crates/michi-api/src/routes/v1/server.rs` (`V1ServerInfo`): anuncia `service: "michi-micro-server"`, `api_version: "v1"`, `auth.strategy: "SERVER_CODE"`, `features: V1Features { ... }`, sin un booleano explícito que confirme que `POST /api/v1/pair/start` está habilitado.
- `vendor/michi-link/schemas/server-info.schema.json`:
  - Nivel raíz: `"additionalProperties": false` -> **NO** permite añadir `pairing_methods` en raíz sin romper el esquema congelado.
  - Objeto `auth`: `"additionalProperties": false` -> **NO** permite añadir `auth.auth_methods` sin romper el esquema congelado.
  - Objeto `features`: `"additionalProperties": { "type": "boolean" }` -> **SÍ** permite un flag booleano aditivo `features.pair_start_v1` con 100% de conformidad JSON Schema Draft-07!
- Mobile `ServerInfoDto.kt`: deserializa `val features: Map<String, JsonElement>? = null`, tolera claves booleanas nuevas y `ServerPinCapabilityPolicy.evaluate(...)` ya reserva el parámetro `explicitCapability: Boolean? = null`:
  - `true` -> `ServerPinCapability.SUPPORTED`
  - `false` -> `ServerPinCapability.UNSUPPORTED`
  - `null` (ausente) -> `ServerPinCapability.UNKNOWN` (compatibilidad segura con servidores R1.7.3.2 congelados).

## 2. Alternativas evaluadas
- **Opción A (Recomendada): `features.pair_start_v1: boolean`** — Compatible con `server-info.schema.json` sin cambios al submódulo `vendor/michi-link`, compatible con `ServerInfoDto.kt` y `ServerPinCapabilityPolicy.kt`, cero cambio en `api_version` o `auth.strategy`, cero material sensible en respuesta pública.
- **Opción B (Descartada para v1):** `auth.auth_methods` o `pairing_methods` en raíz — viola `"additionalProperties": false` en `vendor/michi-link/schemas/server-info.schema.json`.
- **Opción C (Estado actual mientras se aprueba A):** Contrato congelado R1.7.3.2 sin modificación unilateral; clientes antiguos siguen operando y Mobile mantiene `ServerPinCapability.UNKNOWN` + elección explícita del usuario.

## 3. Semántica propuesta para `features.pair_start_v1`
1. `features.pair_start_v1 === true`: el servidor expone y tiene habilitado `POST /api/v1/pair/start` (Ed25519 challenge + PIN solo visible vía admin HTTPS `GET /api/v1/pair/sessions`) y `POST /api/v1/pair/confirm`.
2. `features.pair_start_v1 === false`: el inicio convencional por PIN está explícitamente deshabilitado por política/configuración del servidor; Mobile debe clasificarlo como `UNSUPPORTED` y no ofrecer inicio PIN.
3. Ausente (`undefined`/`null`): servidor anterior a la extensión (`UNKNOWN`); no afirmar soporte negociado ni degradar Home automáticamente.
4. **Invariante de seguridad:** `features.pair_start_v1: true` **nunca** otorga Home Membership ni acceso AirCat, ni permite fallback automático cuando falla Home/TLS/SPKI.

## 4. Fixture validado y handoff
Ver `CONTRACT_FIXTURES/server_info_pair_start_v1_proposal.json` (validado contra `vendor/michi-link/schemas/server-info.schema.json` en `tests/e2e/test_ms_physical_pairing_k201.py::test_gph_02_capability_negotiation_schema_and_proposal`).
