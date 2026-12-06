# K20.1 Glossary & 9-Locale Terminology Decisions (A06 / P10 / P22)

Todos los cambios conservan exactamente las 854 claves y placeholders de `QH_LOCALE_SCHEMA_SHA256` (0 drift de esquema, 0 emojis, 0 cambios de rutas `data-section` ni enums wire).

| Clave | Contexto | ES anterior | ES K20.1 | Rationale | Efecto contractual |
|---|---|---|---|---|---|
| `nav.dashboard` / `hero.dashboard` | Navegación / encabezado principal | Panel | Inicio | Término musical y doméstico coherente con Quiet Hi-Fi (PT: Início) | Ninguno (`data-section="dashboard"` intacto) |
| `hero.chains` | Encabezado página rutas | Cadenas | Rutas de reproducción | Claridad musical sin duplicar `nav.chains` (`Cadenas` / `Rutas configuradas`) | Ninguno (`data-section="chains"` intacto) |
| `qh.compat.pin_help` | Ayuda flujo PIN | Generado cuando un cliente inicia... | En Michi Music Mobile, selecciona este servidor e inicia la vinculación por PIN... (nunca concede Home/AirCat) | Elimina la confusión de que la WebUI genera el PIN y aclara límites de permisos (P25, MS-PH03/04) | Ninguno |
| `qh.compat.pin_initial` | Estado inicial PIN | Actualiza las solicitudes PIN activas... | Esperando una solicitud PIN desde Michi Music Mobile en HTTPS. Actualizar solo consulta solicitudes existentes. | Distingue consulta manual vs generación (P25, SB-02) | Ninguno |
| `qh.compat.pin_empty` | Lista vacía confirmada PIN | No hay solicitudes de PIN activas... | Ningún cliente ha iniciado una solicitud PIN todavía. Inicia la vinculación por PIN en Michi Music Mobile... | Evita interpretar vacío como generador averiado (P26, SB-02) | Ninguno |
| `qh.compat.pin_refresh` | Botón secundario PIN | Actualizar sesiones PIN | Consultar solicitudes PIN | Verbo inequívoco de lectura secundaria, no creación (P25) | Ninguno (`#btn-pin-sessions-refresh` intacto) |
| `qh.compat.legacy_qr` | Compatibilidad heredada | LEGACY · NO HOME / NO AIRCAT | Conservado íntegro en `en.json` y etiqueta de compatibilidad | Preserva contrato y `test_r173_pairing_browser_e2e.py:621` sin debilitar advertencia | Ninguno |

Cobertura de idiomas: `en`, `es`, `pt`, `de`, `fr`, `it`, `ru`, `zh`, `ja` (9/9 catálogos actualizados y verificados con `scripts/test_webui_qh_locale_inventory.py`).
