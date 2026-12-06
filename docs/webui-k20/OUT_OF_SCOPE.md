# WUI-K20 — Registro de Elementos Fuera de Alcance (`OUT_OF_SCOPE.md`)

Elementos observados durante `WUI-K20` que exceden la allowlist de §3 o requieren cambios de backend/API/CI y, conforme a §0.1, **no fueron modificados silenciosamente**:

1. **Capacidad explícita de escritura del volumen `/music` para Importación (relacionado con P06):**
   - *Evidencia:* En despliegues ZimaOS/Docker con `/music:ro`, el backend no expone actualmente un campo booleano de capacidad `library_writable` en `/api/v1/status` o `/api/v1/server/info`.
   - *Impacto:* El frontend no puede inferir si `/music` es solo lectura sin contrato de backend; K20 muestra la ruta confirmada (`/music`) y conserva el error honesto del backend al intentar importar.
   - *Archivos afectados (fuera de allowlist):* `crates/michi-api/src/lib.rs`, `crates/michi-api/src/routes/v1/status.rs`, `spec/v1/webui-actions.json`.
   - *Propuesta futura:* Exponer `features.music_library_writable: Option<bool>` vía prueba controlada o configuración declarativa en un sprint backend dedicado.

2. **Adición de nuevas claves i18n (`QH_LOCALE_SCHEMA_SHA256` en `02-session-locale.js`):**
   - *Evidencia:* `crates/michi-api/webui-js/02-session-locale.js:168` fija `QH_LOCALE_SCHEMA_SHA256`, verificado por `scripts/test_webui_qh_locale_inventory.py:42`. `02-session-locale.js` está fuera de la allowlist K20 (§3).
   - *Impacto:* K20 resolvió todos los requisitos de localización (`P01`, `P06`, `P10`, `P13`) reutilizando claves existentes válidas en los 9 idiomas sin alterar el hash del esquema ni tocar `02-session-locale.js`.
   - *Propuesta futura:* Si en una iteración posterior se requieren nuevas claves i18n dedicadas, autorizar la actualización sincronizada de `02-session-locale.js` y los 9 catálogos JSON.

3. **Integración de K20 en `.github/workflows/ci.yml` y `scripts/verify_webui_post_integration.py`:**
   - *Evidencia:* Ambos archivos están explícitamente congelados fuera de allowlist (§3 y §8.5). `verify_webui_post_integration.py` está ligado a la allowlist histórica de 19 rutas de K19 (`5f854b06` / `fc9a0ed2`) y rechaza legítimamente nuevas rutas K20 (`docs/webui-k20/*`, `tests/e2e/test_webui_k20_*`, `scripts/test_webui_k20_*`, `webui-css/*`, `webui-js/*`).
   - *Propuesta futura:* Tras aprobación visual del operador, autorizar un PR/commit separado para integrar K20 y sus gates `G20-01..G20-12` en CI.

4. **Upload de `*.log` ante fallos en el job `ci-web-ui-k19-48-gates` (observación heredada de HANDOFF-05):**
   - *Archivo (fuera de allowlist):* `.github/workflows/ci.yml:832-840`.
   - *Propuesta futura:* Añadir `${{ runner.temp }}/webui-k19-48-gates/*.log` al paso de upload en un cambio CI autorizado aparte.
