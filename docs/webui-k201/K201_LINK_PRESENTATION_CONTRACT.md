# K20.1 Michi Link Presentation Contract (A07 / P18 / P23–P34)

Este contrato documenta exclusivamente la **proyección de presentación local** en `#page-michilink`. No añade endpoints ni modifica el protocolo congelado `v1+r1.7.2+ml006-locked`.

## 1. Arquitectura en 3 áreas

1. **Área 1 — Conectar un dispositivo (`data-qh-link-area="connect"`):**
   - Única CTA primaria (`btn-primary`): `#btn-home-qr-generate` (Michi Home QR sobre HTTPS).
   - Banner de diagnóstico `#home-pairing-diagnostic` siempre visible fuera de regiones colapsadas.
   - `#home-qr-container` + `#home-pending-enrollments-section` co-ubicados para continuidad QR → solicitud → aprobación explícita (`P31`) y resultado observado (`#home-enrollment-feedback`, `P33`).
   - `#pin-pairing-panel` con botón secundario `btn-ghost` (`#btn-pin-sessions-refresh`) que consulta solicitudes iniciadas por Mobile (`P25`/`P26`).
2. **Área 2 — Mis dispositivos (`data-qh-link-area="devices"`):**
   - Dos paneles de autoridad separada en grid adaptable: `#michilink-home-roster-section` (miembros Michi Home) y `#ecosystem-devices` (dispositivos legacy/convencionales; nunca fusionados ni deduplicados por nombre o IP).
3. **Área 3 — Diagnóstico y seguridad (`data-qh-link-area="diagnostics"`):**
   - Grid compacto con divulgación progresiva (`.qh-link-details`) para dirección del servidor (`#server-url-input`, `#features-grid`), AirCat/TLS (`#aircat-producer-panel`), descubrimiento LAN (`#discovery-readiness-panel`) y autodiagnóstico (`#michilink-self-test-results`), más tarjeta secundaria punteada de compatibilidad heredada (`#qr-pairing-panel`, botón `btn-ghost`).

## 2. Máquina de estados de presentación (solo evidencia observada)

| Estado visual | Evidencia obligatoria | Acción principal / secundaria | Garantía de seguridad |
|---|---|---|---|
| No autenticado / no admin / HTTP | `!qhHomeAdmin()` | Banner `qh.compat.admin_help` + enlace HTTPS si conocido | Cero PINs, cero QR, botones admin deshabilitados |
| TLS no configurado / listener no listo | `aircatStatus.tls_configured !== true \|\| tls_listener_ready !== true` | Banner `qh.compat.home_tls_setup`, guía diagnóstico | Rechazo fail-closed antes de pedir QR |
| Home QR activo | Payload válido `michi.aircat.home.enrollment.v1` + SVG + `expiresAtMillis > Date.now()` | Escanear en Mobile / Regenerar / Cerrar / Copiar JSON | Aviso trust Android visible si no verificado; expiración limpia blob/DOM |
| Solicitud Home pendiente | Registro real de `GET /api/v1/home/enrollments/pending` | Aprobar (`btn-primary`) / Rechazar (`btn-ghost`) por `request_id` | Reconciliación por clave estable `data-home-request-id`; foco preservado; sin autoaprobación |
| PIN esperando / vacío | `GET /api/v1/pair/sessions` exitoso con `sessions: []` | Instrucción iniciar en Mobile / Consultar solicitudes (`btn-ghost`) | No implica fallo del servidor; nunca genera PIN desde WebUI |
| PIN disponible | `status === 'pending'`, `/^[0-9]{6}$/` (conservando ceros iniciales), `expires_in_seconds > 0`, admin HTTPS | Introducir en Mobile / Cancelar sesión (`data-pin-cancel-session`) | Reconciliación por `data-pin-session-id`; timer local de expiración purga `.pin-code-display` al caducar |
| PIN terminal / logout / epoch | `confirmed`, `cancelled`, `expired`, `exhausted`, `failed`, o cambio de `_authEpoch` | Mostrar estado real (`qh.compat.pin_unavailable`) | Eliminación inmediata de `.pin-code-display` y rechazo de respuestas obsoletas |
