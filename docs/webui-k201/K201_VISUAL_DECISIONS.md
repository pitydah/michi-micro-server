# K20.1 Visual & Architectural Decisions (Amber ADRs)

## ADR-K201-01: Reorganización de `#page-michilink` en 3 áreas orientadas a tarea (A07)
- **Motivo:** En K20 `#page-michilink` apilaba 8 paneles planos y 4 botones `btn-primary` simultáneos (`#btn-home-qr-generate`, `#btn-pin-sessions-refresh`, `#qh-qr-generate`, `load-discovery-diagnostics`), dificultando identificar el flujo principal y haciendo parecer que "Actualizar sesiones PIN" generaba códigos.
- **Alternativas evaluadas:** (a) Wizard modal a pantalla completa (descartado: rompe canon Quiet Hi-Fi y oculta selectores requeridos por E2E R1.7.3); (b) Tabs que ocultan paneles PIN/Legacy (descartado: rompe visibilidad directa de `#btn-pin-sessions-refresh` y `#qr-pairing-panel` en `test_r173_pairing_browser_e2e.py`); (c) **Elegida:** 3 áreas inline con grids adaptables (`1024px+` 2 columnas), 1 único `btn-primary`, divulgación progresiva de detalles técnicos y preservación 1:1 de todos los IDs y controles.
- **Región visual autorizada:** `#page-michilink`.
- **Controles conservados:** 100% de los IDs y 94 acciones del manifiesto `spec/v1/webui-actions.json`.
- **Rollback:** Revertir commit `228e5b8`.

## ADR-K201-02: Proyección compacta de ID de servidor en pie lateral (A04 / P20)
- **Motivo:** En K20 el UUID de 36 caracteres envolvía a 3–4 líneas dentro de `.sidebar-footer` y las etiquetas humanas usaban `--font-mono`.
- **Decisión:** Mostrar formato compacto inequívoco (`8…4`, p. ej. `02e806d1…72b4`) en una sola línea tabular/mono con UUID íntegro en `data-full-id`, `title`, `aria-label` y verbatim en Estado (`.qh-status-details`) y Michi Link (`#server-info-id`), sin introducir tab-stops adicionales dentro de `#sidebar` (preservando `Shift+Tab -> chains` en drawer).
- **Región visual autorizada:** `.sidebar-footer`.
- **Rollback:** Revertir commit `63ce59a`.

## ADR-K201-03: Resumen compacto en Ajustes cuando estado observado y guardado coinciden (A03 / P19)
- **Motivo:** Evitar repetición literal «En uso aquí: Oscuro; preferencia del servidor: Oscuro» cuando hay igualdad confirmada, manteniendo visibles todos los estados de divergencia, lock, pending, draft, error y `system` vs tema efectivo.
- **Decisión:** Mostrar valor localizado compacto (y `Sistema (Oscuro/Claro)` para `theme=system`) con `dataset.synced="true"` y el mensaje completo en `title` únicamente cuando `state.known && !state.locked && !state.pending && !state.different && !draft && active === saved`.
- **Región visual autorizada:** `#page-settings .qh-setting-state`.
- **Rollback:** Revertir commit `24818fb`.
