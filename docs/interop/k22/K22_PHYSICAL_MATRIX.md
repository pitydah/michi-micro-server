# K22 Physical Validation Matrix — ZimaOS + Android (I06 / H20 / MS-PH10)

- Overall Physical Gate `H20` Status: **NO-GO (PENDING PHYSICAL EXECUTION)**
- Incident `MS-PH10` Status: **ROOT_CAUSE_PENDING (NO PHYSICAL CAPTURE YET)**
- Production Readiness: **`READY_FOR_PRODUCTION = false`**

## Physical Test Matrix (To Be Executed on Real ZimaOS + Physical Android Device)

| Case ID | Scenario | Target Topology | Expected Server Outcome | Expected Mobile Outcome | Status |
| --- | --- | --- | --- | --- | --- |
| PH-01 | Cold-start HTTPS TLS bootstrap + `/api/v1/server/info` | ZimaOS Docker (`host` net, `/music:ro`, `/cache:rw`) + Android LAN | `tls_ready: true`, strict TLS cert, `200 OK` | Discovers server via mDNS/Whisker; `ServerPinCapability = UNKNOWN` | NOT_EXECUTED |
| PH-02 | Michi Home QR enrollment end-to-end (`MS-PH10` repro/closure) | Android APK 967 + ZimaOS WebUI Admin over HTTPS | `POST /api/v1/home/enrollment/request` -> `202`, admin approve -> `200`, Home member persisted in SQLite | Mobile scans QR, registers anchor, receives membership cert, authenticates protected call (`GET /api/v1/access/me`) | NOT_EXECUTED (`MS-PH10` OPEN) |
| PH-03 | Canonical PIN pairing (`POST /pair/start` -> admin view -> `POST /pair/confirm`) | Android APK 967 + ZimaOS WebUI Admin over HTTPS | `200 OK` start, PIN visible only to HTTPS admin, `200 OK` confirm, single-use PIN wiped | Mobile stores device token, completes authenticated `GET /api/v1/tracks` | NOT_EXECUTED |
| PH-04 | Granular ACL enforcement + instant revocation (`MSH01`/`MSH02`) | Android paired as `listener` -> upgraded to `controller` -> revoked via WebUI `#msh-access-grants-panel` | `403 SCOPE_DENIED` on playback control while `listener`; `200 OK` as `controller`; `403 GRANT_REVOKED` + SSE disconnect on revoke | Mobile reflects revoked state without crash or infinite retry loop | NOT_EXECUTED |
| PH-05 | Paginated catalog + `/albums` + artwork ETag `304` (`MSH03`) | 500+ real tracks on ZimaOS `/music:ro` | Bounded page response, deterministic `alb_<16hex>`, `304 Not Modified` on `If-None-Match` | Smooth infinite scroll and cached album covers | NOT_EXECUTED |
| PH-06 | Remote playlist edit + version conflict `409` (`MSH04`) | WebUI + Android editing same playlist | `409 PLAYLIST_VERSION_CONFLICT` on stale `If-Match`; zero host `file_path` in JSON/M3U | Mobile reloads latest playlist version cleanly | NOT_EXECUTED |
| PH-07 | AirCat Pull + AirCat Push under `/music:ro` (`MSH07`/`MSH08`) | ZimaOS with `/music:ro` + Android AirCat push | Pull verified with `aircat:pull`; Push completes `VERIFIED` and returns honest `202 Accepted` (`IMPORT_PENDING`, `MUSIC_ROOT_READ_ONLY`) | Mobile shows staged/import-pending status honestly (not false published) | NOT_EXECUTED |
| PH-08 | Container restart persistence + revocation survival | `docker restart michi-micro-server` on ZimaOS | SQLite migrations 056–058 intact; revoked grants remain revoked; AirCat push sessions survive restart | Mobile reconnects cleanly; revoked device remains denied | NOT_EXECUTED |
| PH-09 | Rollback verification | Revert ZimaOS compose tag to certified `00fd9faa` image | Previous image boots cleanly against preserved backup snapshot | Baseline functionality restored | NOT_EXECUTED |
