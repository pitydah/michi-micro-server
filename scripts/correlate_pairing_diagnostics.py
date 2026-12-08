#!/usr/bin/env python3
"""K22 I03: Offline differential correlator for Mobile MichiInterop and Server michi_pairing_boundary logs.

Correlates Mobile `PairingDiagnostics` (`MichiInterop`) events with Micro Server
`michi_pairing_boundary` events without requiring any new wire header or raw secrets.

Handles:
- Clock skew (`--skew-ms`) and fixed clock offset (`--clock-offset-ms`)
- Optional operator-supplied `--server-michi-id` verified against Mobile `origin=o_<12hex>`
- Concurrent sessions classified explicitly as `AMBIGUOUS` (never silently disambiguated)
- Lost responses (`UNMATCHED_RESPONSE_LOST`) vs client-only local phases (`CLIENT_ONLY`)
- Deterministic identification of the first failed transition
"""

from __future__ import annotations

import argparse
import datetime as dt
import hashlib
import json
import pathlib
import re
import sys
from dataclasses import asdict, dataclass, field
from typing import Any, Dict, List, Optional, Tuple

ISO_TS_RE = re.compile(
    r"(\d{4}-\d{2}-\d{2}[T ]\d{2}:\d{2}:\d{2}(?:\.\d{1,9})?(?:Z|[+-]\d{2}:?\d{2})?)"
)
KV_RE = re.compile(r"\b([A-Za-z_][A-Za-z0-9_]*)=([^\s\",]+)")
UUID_SEG_RE = re.compile(
    r"/[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}(?=/|$)"
)

MOBILE_TO_SERVER_PHASES: Dict[str, set[str]] = {
    "PIN_START": {"pin_start"},
    "PIN_CONFIRM": {"pin_confirm"},
    "CANCELLATION": {"pin_cancel"},
    "HOME_REQUEST_STARTED": {"home_request"},
    "HOME_REQUEST_SENT": {"home_request"},
    "HOME_RESPONSE": {"home_request"},
    "APPROVAL": {"home_approve", "home_reject"},
    "AUTHENTICATION": {"auth_challenge", "auth_session"},
    "PROTECTED_OPERATION": {"protected_op", "aircat_manifest", "aircat_authorize", "aircat_download"},
    "REVOCATION": {"home_reject", "home_revoke"},
    "ERROR": {
        "pin_start",
        "pin_confirm",
        "pin_cancel",
        "home_request",
        "home_approve",
        "home_reject",
        "auth_challenge",
        "auth_session",
    },
}

SECRET_SENTINEL_RE = re.compile(
    r"(?i)(michi_home_[A-Za-z0-9_\-]+|michi_dev_[A-Za-z0-9_\-]+|Bearer\s+[A-Za-z0-9._\-]+|"
    r"(?:pin|claim_token|session_token|nonce|signature|password)=[^\s\",]+)"
)


def redact_secrets(text: str) -> str:
    """Redacts any accidental bearer/session token, PIN, claim token, or signature sentinel."""
    return SECRET_SENTINEL_RE.sub("[REDACTED]", text)

CLIENT_ONLY_PHASES = {
    "DISCOVERY",
    "SERVER_SELECTION",
    "PREPARATION",
    "QR_RECEIVED",
    "QR_VALIDATED",
    "ANCHOR_REGISTERED",
    "HOME_PERSISTED",
    "MEMBERSHIP_VERIFIED",
    "PERSISTENCE",
    "RECONCILIATION",
}


def compute_mobile_origin_id(source_michi_id: str) -> str:
    """Exact mirror of Mobile PairingDiagnostics.originId(): 'o_' + sha256(id)[:12]."""
    digest = hashlib.sha256(source_michi_id.encode("utf-8")).hexdigest()
    return f"o_{digest[:12]}"


def compute_server_boundary_ref(raw_id: str) -> str:
    """Exact mirror of Server pseudonymize_boundary_id(): 'id#' + sha256(id)[:8]."""
    digest = hashlib.sha256(raw_id.encode("utf-8")).hexdigest()
    return f"id#{digest[:8]}"


def normalize_route(path: Optional[str]) -> Optional[str]:
    if not path:
        return None
    cleaned = path.split("?", 1)[0].strip()
    return UUID_SEG_RE.sub("/:id", cleaned)


def parse_timestamp_ms(raw: Optional[str]) -> Optional[int]:
    if not raw:
        return None
    s = raw.strip()
    if s.endswith("Z"):
        s = s[:-1] + "+00:00"
    try:
        parsed = dt.datetime.fromisoformat(s)
    except ValueError:
        return None
    if parsed.tzinfo is None:
        parsed = parsed.replace(tzinfo=dt.timezone.utc)
    return int(parsed.timestamp() * 1000)


@dataclass
class MobileEvent:
    line_no: int
    ts_ms: Optional[int]
    op: str
    phase: str
    modality: str
    result: str
    origin: Optional[str] = None
    method: Optional[str] = None
    path: Optional[str] = None
    status: Optional[int] = None
    code: Optional[str] = None
    duration_ms: Optional[int] = None
    attempt: Optional[int] = None


@dataclass
class ServerEvent:
    line_no: int
    ts_ms: Optional[int]
    phase: str
    route: str
    status: Optional[int] = None
    reason: Optional[str] = None
    session_ref: Optional[str] = None
    request_ref: Optional[str] = None
    client_ref: Optional[str] = None
    entity_ref: Optional[str] = None


@dataclass
class CorrelatedRecord:
    mobile_line: int
    op: str
    mobile_phase: str
    mobile_result: str
    mobile_status: Optional[int]
    classification: str
    server_lines: List[int] = field(default_factory=list)
    delta_ms: Optional[int] = None
    origin_verified: Optional[bool] = None
    notes: str = ""


def parse_mobile_logs(text: str) -> List[MobileEvent]:
    events: List[MobileEvent] = []
    for idx, line in enumerate(text.splitlines(), start=1):
        if "MichiInterop" not in line and "op=" not in line:
            continue
        kv = dict(KV_RE.findall(line))
        if not {"op", "phase", "modality", "result"}.issubset(kv.keys()):
            continue
        ts_m = ISO_TS_RE.search(line)
        ts_ms = parse_timestamp_ms(ts_m.group(1)) if ts_m else None
        events.append(
            MobileEvent(
                line_no=idx,
                ts_ms=ts_ms,
                op=kv["op"],
                phase=kv["phase"],
                modality=kv["modality"],
                result=kv["result"],
                origin=kv.get("origin"),
                method=kv.get("method"),
                path=normalize_route(kv.get("path")),
                status=int(kv["status"]) if kv.get("status", "").isdigit() else None,
                code=kv.get("code"),
                duration_ms=int(kv["durationMs"]) if kv.get("durationMs", "").isdigit() else None,
                attempt=int(kv["attempt"]) if kv.get("attempt", "").isdigit() else None,
            )
        )
    return events


def parse_server_logs(text: str) -> List[ServerEvent]:
    events: List[ServerEvent] = []
    for idx, line in enumerate(text.splitlines(), start=1):
        stripped = line.strip()
        if not stripped:
            continue
        # Support JSON tracing lines as well as key=value text lines.
        if stripped.startswith("{") and stripped.endswith("}"):
            try:
                obj = json.loads(stripped)
            except json.JSONDecodeError:
                obj = None
            if isinstance(obj, dict):
                target = obj.get("target", "")
                fields = obj.get("fields", obj)
                if target == "michi_pairing_boundary" or (
                    isinstance(fields, dict) and "phase" in fields and "route" in fields
                ):
                    ts_ms = parse_timestamp_ms(str(obj.get("timestamp") or obj.get("ts") or ""))
                    st_raw = fields.get("status")
                    events.append(
                        ServerEvent(
                            line_no=idx,
                            ts_ms=ts_ms,
                            phase=str(fields.get("phase", "")),
                            route=normalize_route(str(fields.get("route", ""))) or "",
                            status=int(st_raw) if isinstance(st_raw, int) or str(st_raw).isdigit() else None,
                            reason=fields.get("reason"),
                            session_ref=fields.get("session_ref"),
                            request_ref=fields.get("request_ref"),
                            client_ref=fields.get("client_ref"),
                            entity_ref=fields.get("entity_ref"),
                        )
                    )
                continue

        if "michi_pairing_boundary" not in line:
            continue
        kv = dict(KV_RE.findall(line))
        if "phase" not in kv or "route" not in kv:
            continue
        ts_m = ISO_TS_RE.search(line)
        ts_ms = parse_timestamp_ms(ts_m.group(1)) if ts_m else None
        events.append(
            ServerEvent(
                line_no=idx,
                ts_ms=ts_ms,
                phase=kv["phase"].strip('"'),
                route=normalize_route(kv["route"].strip('"')) or "",
                status=int(kv["status"]) if kv.get("status", "").isdigit() else None,
                reason=kv.get("reason"),
                session_ref=kv.get("session_ref"),
                request_ref=kv.get("request_ref"),
                client_ref=kv.get("client_ref"),
                entity_ref=kv.get("entity_ref"),
            )
        )
    return events


def correlate(
    mobile_events: List[MobileEvent],
    server_events: List[ServerEvent],
    skew_ms: int = 3000,
    clock_offset_ms: int = 0,
    server_michi_id: Optional[str] = None,
) -> Dict[str, Any]:
    expected_origin = compute_mobile_origin_id(server_michi_id) if server_michi_id else None
    records: List[CorrelatedRecord] = []
    first_failure: Optional[Dict[str, Any]] = None

    for mev in mobile_events:
        origin_verified: Optional[bool] = None
        if expected_origin is not None and mev.origin is not None:
            origin_verified = mev.origin == expected_origin

        # R4-B06 (Mobile master KR25-KR32): `HOME_REQUEST_REUSED` represents client-side reuse of
        # an existing pending enrollment request without issuing a fresh signed POST request.
        # Classify distinctly from `HOME_REQUEST_SENT` and NEVER infer a server signature event.
        if mev.phase == "HOME_REQUEST_REUSED":
            rec = CorrelatedRecord(
                mobile_line=mev.line_no,
                op=redact_secrets(mev.op),
                mobile_phase=mev.phase,
                mobile_result=mev.result,
                mobile_status=mev.status,
                classification="CLIENT_REUSED_REQUEST",
                origin_verified=origin_verified,
                notes="Client reused an existing pending Home enrollment request locally; no new server home_request signature inferred.",
            )
            records.append(rec)
            if first_failure is None and mev.result == "FAILED":
                first_failure = asdict(rec)
            continue

        if mev.phase in CLIENT_ONLY_PHASES and not mev.path:
            rec = CorrelatedRecord(
                mobile_line=mev.line_no,
                op=redact_secrets(mev.op),
                mobile_phase=mev.phase,
                mobile_result=mev.result,
                mobile_status=mev.status,
                classification="CLIENT_ONLY",
                origin_verified=origin_verified,
                notes="Local Mobile transition without server boundary hop.",
            )
            records.append(rec)
            if first_failure is None and mev.result == "FAILED":
                first_failure = asdict(rec)
            continue

        # If origin explicitly mismatches operator-supplied server_michi_id, do not match this server.
        if origin_verified is False:
            rec = CorrelatedRecord(
                mobile_line=mev.line_no,
                op=mev.op,
                mobile_phase=mev.phase,
                mobile_result=mev.result,
                mobile_status=mev.status,
                classification="ORIGIN_MISMATCH",
                origin_verified=False,
                notes=f"Mobile origin {mev.origin} does not match expected {expected_origin}.",
            )
            records.append(rec)
            if first_failure is None and mev.result == "FAILED":
                first_failure = asdict(rec)
            continue

        allowed_phases = MOBILE_TO_SERVER_PHASES.get(mev.phase, set())
        candidates: List[Tuple[ServerEvent, Optional[int]]] = []
        for sev in server_events:
            if allowed_phases and sev.phase not in allowed_phases:
                continue
            if mev.path and sev.route and mev.path != sev.route:
                continue
            if mev.status is not None and sev.status is not None and mev.status != sev.status:
                continue
            delta: Optional[int] = None
            if mev.ts_ms is not None and sev.ts_ms is not None:
                adjusted_mobile = mev.ts_ms + clock_offset_ms
                delta = sev.ts_ms - adjusted_mobile
                if abs(delta) > skew_ms:
                    continue
            candidates.append((sev, delta))

        if len(candidates) == 1:
            sev, delta = candidates[0]
            classification = (
                "MATCHED_RESPONSE_LOST"
                if mev.status is None and sev.status is not None and mev.result == "FAILED"
                else "MATCHED"
            )
            notes = (
                f"Server logged status={sev.status} phase={sev.phase} reason={sev.reason or 'none'} "
                f"while Mobile recorded no HTTP status (possible response loss)."
                if classification == "MATCHED_RESPONSE_LOST"
                else f"Unique match: server phase={sev.phase} status={sev.status} reason={sev.reason or 'none'}."
            )
            rec = CorrelatedRecord(
                mobile_line=mev.line_no,
                op=redact_secrets(mev.op),
                mobile_phase=mev.phase,
                mobile_result=mev.result,
                mobile_status=mev.status,
                classification=classification,
                server_lines=[sev.line_no],
                delta_ms=delta,
                origin_verified=origin_verified,
                notes=redact_secrets(notes),
            )
        elif len(candidates) > 1:
            rec = CorrelatedRecord(
                mobile_line=mev.line_no,
                op=redact_secrets(mev.op),
                mobile_phase=mev.phase,
                mobile_result=mev.result,
                mobile_status=mev.status,
                classification="AMBIGUOUS",
                server_lines=[c[0].line_no for c in candidates],
                delta_ms=candidates[0][1],
                origin_verified=origin_verified,
                notes=redact_secrets(
                    f"{len(candidates)} concurrent server boundary candidates matched within skew window (+/-{skew_ms}ms); manual review required."
                ),
            )
        else:
            classification = "UNMATCHED_RESPONSE_LOST" if mev.status is None else "UNMATCHED_SERVER_SILENT"
            rec = CorrelatedRecord(
                mobile_line=mev.line_no,
                op=redact_secrets(mev.op),
                mobile_phase=mev.phase,
                mobile_result=mev.result,
                mobile_status=mev.status,
                classification=classification,
                origin_verified=origin_verified,
                notes="No matching server boundary event found within skew window.",
            )

        records.append(rec)
        if first_failure is None and (
            mev.result == "FAILED"
            or (mev.status is not None and mev.status >= 400)
            or rec.classification in {"MATCHED_RESPONSE_LOST", "UNMATCHED_RESPONSE_LOST"}
        ):
            first_failure = asdict(rec)

    summary = {
        "mobile_events": len(mobile_events),
        "server_events": len(server_events),
        "matched": sum(1 for r in records if r.classification == "MATCHED"),
        "matched_response_lost": sum(1 for r in records if r.classification == "MATCHED_RESPONSE_LOST"),
        "ambiguous": sum(1 for r in records if r.classification == "AMBIGUOUS"),
        "unmatched": sum(
            1
            for r in records
            if r.classification in {"UNMATCHED_RESPONSE_LOST", "UNMATCHED_SERVER_SILENT", "ORIGIN_MISMATCH"}
        ),
        "client_only": sum(1 for r in records if r.classification == "CLIENT_ONLY"),
        "client_reused_request": sum(1 for r in records if r.classification == "CLIENT_REUSED_REQUEST"),
    }
    return {
        "schema_version": "k22-pairing-correlator/v1",
        "skew_ms": skew_ms,
        "clock_offset_ms": clock_offset_ms,
        "expected_origin": expected_origin,
        "summary": summary,
        "first_failure": first_failure,
        "records": [asdict(r) for r in records],
    }


def main(argv: Optional[List[str]] = None) -> int:
    parser = argparse.ArgumentParser(description="Correlate Mobile MichiInterop and Server michi_pairing_boundary logs.")
    parser.add_argument("--mobile-log", required=True, type=pathlib.Path)
    parser.add_argument("--server-log", required=True, type=pathlib.Path)
    parser.add_argument("--skew-ms", type=int, default=3000)
    parser.add_argument("--clock-offset-ms", type=int, default=0)
    parser.add_argument("--server-michi-id", default=None)
    parser.add_argument("--json", action="store_true", dest="as_json")
    args = parser.parse_args(argv)

    mobile_events = parse_mobile_logs(args.mobile_log.read_text(encoding="utf-8"))
    server_events = parse_server_logs(args.server_log.read_text(encoding="utf-8"))
    report = correlate(
        mobile_events,
        server_events,
        skew_ms=args.skew_ms,
        clock_offset_ms=args.clock_offset_ms,
        server_michi_id=args.server_michi_id,
    )
    if args.as_json:
        print(json.dumps(report, indent=2))
    else:
        s = report["summary"]
        print(
            f"Correlated mobile={s['mobile_events']} server={s['server_events']} "
            f"matched={s['matched']} response_lost={s['matched_response_lost']} "
            f"ambiguous={s['ambiguous']} unmatched={s['unmatched']} client_only={s['client_only']}"
        )
        if report["first_failure"]:
            ff = report["first_failure"]
            print(
                f"First failure: op={ff['op']} phase={ff['mobile_phase']} "
                f"classification={ff['classification']} status={ff['mobile_status']} notes={ff['notes']}"
            )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
