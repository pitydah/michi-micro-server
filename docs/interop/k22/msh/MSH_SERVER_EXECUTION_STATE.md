# MSH Server Execution State (K22-R2)

- Track: `MSH` (Michi Hub Server Backend — 100 independent points)
- Base HEAD: `00fd9faa925bf826a2d98bd132f8c748203f8ef0`
- Mobile Reference (read-only): `7f98a046e307a3262d526f0ba61d078006387fad` (`LinkClient.kt`, `PlaylistDetailDto.kt`, `AlbumDto.kt`, `ServerInfoDto.kt`)
- Frozen Link Submodule: `c21692c8a47e6d141df8d3a26fed619a1cc531ff`

## Gates Status

| Gate | Scope | Tickets | Status |
| --- | --- | --- | --- |
| G0 | Contract, route, and permission audit | Preflight | COMPLETED |
| G1 | Typed principal, granular ACL, migrations, `/api/v1/access/me`, admin grant API | MSH01, MSH02 | IN_PROGRESS |
| G2 | Paginated catalog (`/tracks`, `/albums`, `/albums/:id`, `/search`, `/artwork/:id`) and versioned playlists | MSH03, MSH04 | PENDING |
| G3 | Autonomous playback, shared queue, idempotency, Signal Truth, reliable scoped SSE | MSH05, MSH06 | PENDING |
| G4 | Scoped AirCat pull + durable AirCat push state machine (`/music:ro` honest) | MSH07, MSH08 | PENDING |
| G5 | Sync opt-in owner isolation, scoped outputs/rooms, Hub summary DTO, CAS settings | MSH09, MSH10 | PENDING |
| G6 | MSH certification, 45 criteria `V01..V45`, patches, Docker strict-TLS smoke | C04, C05 | PENDING |

## Hard Guardrails

- Zero WebUI CSS/HTML/JS edits inside MSH commits.
- Zero modifications to `/home/cristian/michi-music-mobile` or frozen `vendor/michi-link`.
- Zero emojis in code, docs, or commits.
- Fail closed on DB error (`503`), missing/invalid proxy IP, unknown scopes, or revoked principals.
