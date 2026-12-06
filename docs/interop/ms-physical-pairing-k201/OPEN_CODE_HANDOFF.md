# Handoff to OpenCode (Mobile) & Michi Link Maintainers — K20.1

## 1. Confirmación sobre `SB-01`, `SB-02` y `SB-03`
- **SB-03 (contrato PIN congelado):** Confirmado 100% operativo sin defectos internos en `crates/michi-api/src/routes/v1/pair.rs` (`pair/start`, `pair/sessions` HTTPS admin `no-store`, `pair/confirm`, wrong PIN, anti-replay, rate limit, cancelación atómica irreversible). No se modificó la criptografía ni el contrato congelado.
- **SB-02 (copy WebUI para lista PIN vacía):** Implementado en K20.1 (`A07` / `A06`) en los 9 idiomas. La WebUI distingue claramente «ningún cliente ha iniciado solicitud PIN todavía» vs error vs sesión activa, y `#btn-pin-sessions-refresh` es ahora acción secundaria (`btn-ghost`).
- **SB-01 (`features.pair_start_v1`):**
  - Verificado que `vendor/michi-link/schemas/server-info.schema.json` define `features` con `"additionalProperties": { "type": "boolean" }` (a diferencia de raíz y `auth`, que tienen `"additionalProperties": false`).
  - Verificado que `ServerInfoDto.kt` deserializa `features: Map<String, JsonElement>?` y `ServerPinCapabilityPolicy.evaluate(..., explicitCapability: Boolean?)` ya soporta `true -> SUPPORTED`, `false -> UNSUPPORTED`, `null -> UNKNOWN`.
  - **Propuesta concreta:** acordar el nombre exacto `features.pair_start_v1` (booleano) con fixture de referencia `docs/interop/ms-physical-pairing-k201/CONTRACT_FIXTURES/server_info_pair_start_v1_proposal.json`.
  - **Acción requerida en Mobile (OpenCode):**
    1. Confirmar aceptación de `features.pair_start_v1`.
    2. Conectar `ServerInfoDto.features["pair_start_v1"]` al parámetro `explicitCapability` de `ServerPinCapabilityPolicy.evaluate(...)`.
    3. Revisar el retorno anticipado de Home en Mobile 938 cuando el operador elige explícitamente PIN convencional (`MS-PH03`), manteniendo prohibido cualquier fallback automático de Home a PIN ante fallos TLS/SPKI/identidad.
    4. Ejecutar la matriz física `F01–F10` (`H20`) con APK 938 (variante CA privada) contra el candidato K20.1 desplegado por el operador en ZimaOS.
