# K20.1 Out of Scope & External Blockers

Elementos explícitamente fuera de alcance o bloqueados externamente (no acreditados como PASS local):

1. **Acuerdo contractual interrepositorio (`MS-PH02` / `SB-01`):** La activación definitiva de `features.pair_start_v1` en `GET /api/v1/server/info` y su consumo en Mobile (`ServerPinCapabilityPolicy`) requiere acuerdo con OpenCode y actualización coordinada de Mobile/Link. K20.1 entrega ADR, fixture validado contra `vendor/michi-link/schemas/server-info.schema.json` y pruebas de compatibilidad sin mutar unilateralmente el contrato congelado `v1+r1.7.2+ml006-locked`.
2. **Validación física con teléfono Android y APK 938 (`H20` / `MS-PH09`):** Requiere hardware físico en LAN con ZimaOS. El estado físico permanece `BLOCKED_EXTERNAL` / `PHYSICAL_VALIDATION_FAILED` hasta re-ejecución física posterior al despliegue autorizado.
3. **Safari nativo macOS/iOS:** WebKit sobre Linux se ejecuta en la matriz multinavegador, pero no sustituye Safari nativo.
4. **Revisión visual humana:** Los mosaicos BEFORE/AFTER/DIFF se entregan para inspección humana (`OPERATOR_REVIEW_PENDING`).
5. **Merge a `main`, publicación GHCR, GitHub Releases y despliegue en ZimaOS:** Prohibidos en este mandato; requieren autorización explícita posterior del operador.
6. **Detección de permisos OS de carpetas de música (`/music`):** El backend actual no expone un campo contractual de permisos de solo lectura por carpeta; la WebUI informa la ruta confirmada y formatos admitidos sin adivinar permisos.
