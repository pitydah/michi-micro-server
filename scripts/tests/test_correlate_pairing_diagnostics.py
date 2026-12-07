#!/usr/bin/env python3
"""K22 I03: Tests for the offline differential Mobile/Server pairing diagnostics correlator."""

import json
import pathlib
import subprocess
import sys
import tempfile

ROOT = pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "scripts"))

import correlate_pairing_diagnostics as corr  # noqa: E402


def test_origin_hash_matches_mobile_pairing_diagnostics():
    # 'o_' + sha256(source)[:12]
    origin = corr.compute_mobile_origin_id("michi_server_demo_01")
    assert origin.startswith("o_") and len(origin) == 14
    ref = corr.compute_server_boundary_ref("michi_server_demo_01")
    assert ref.startswith("id#") and len(ref) == 11


def test_clean_pin_and_home_correlation_with_clock_offset():
    server_id = "michi_zima_home_alpha"
    origin = corr.compute_mobile_origin_id(server_id)
    mobile_log = "\n".join(
        [
            f"2026-12-07T12:00:00.000Z I MichiInterop: op=op1 phase=QR_VALIDATED modality=HOME_MEMBERSHIP result=COMPLETED origin={origin}",
            f"2026-12-07T12:00:01.000Z I MichiInterop: op=op1 phase=HOME_RESPONSE modality=HOME_MEMBERSHIP result=COMPLETED origin={origin} method=POST path=/api/v1/home/enrollment/request status=202",
            f"2026-12-07T12:00:05.000Z I MichiInterop: op=op2 phase=PIN_START modality=PIN result=COMPLETED origin={origin} method=POST path=/api/v1/pair/start status=200",
            f"2026-12-07T12:00:09.000Z I MichiInterop: op=op2 phase=PIN_CONFIRM modality=PIN result=FAILED origin={origin} method=POST path=/api/v1/pair/confirm status=401 code=PAIRING_PIN_MISMATCH",
        ]
    )
    # Server clock is +5000ms ahead of Android
    server_log = "\n".join(
        [
            '2026-12-07T12:00:06.100Z INFO michi_pairing_boundary: phase=home_request route=/api/v1/home/enrollment/request status=202 request_ref=id#11223344 client_ref=id#aabbccdd',
            json.dumps(
                {
                    "timestamp": "2026-12-07T12:00:10.050Z",
                    "target": "michi_pairing_boundary",
                    "fields": {
                        "phase": "pin_start",
                        "route": "/api/v1/pair/start",
                        "status": 200,
                        "session_ref": "id#55667788",
                    },
                }
            ),
            '2026-12-07T12:00:14.200Z WARN michi_pairing_boundary: phase=pin_confirm route=/api/v1/pair/confirm status=401 reason=PIN_MISMATCH entity_ref=id#55667788',
        ]
    )
    res = corr.correlate(
        corr.parse_mobile_logs(mobile_log),
        corr.parse_server_logs(server_log),
        skew_ms=1000,
        clock_offset_ms=5000,
        server_michi_id=server_id,
    )
    assert res["summary"]["client_only"] == 1
    assert res["summary"]["matched"] == 3
    assert res["summary"]["ambiguous"] == 0
    assert res["first_failure"] is not None
    assert res["first_failure"]["mobile_phase"] == "PIN_CONFIRM"
    assert res["first_failure"]["mobile_status"] == 401


def test_concurrent_sessions_flagged_ambiguous():
    mobile_log = (
        "2026-12-07T12:00:10.000Z I MichiInterop: op=opA phase=PIN_START modality=PIN "
        "result=COMPLETED method=POST path=/api/v1/pair/start status=200\n"
    )
    server_log = "\n".join(
        [
            "2026-12-07T12:00:10.100Z INFO michi_pairing_boundary: phase=pin_start route=/api/v1/pair/start status=200 session_ref=id#aaaa1111",
            "2026-12-07T12:00:10.250Z INFO michi_pairing_boundary: phase=pin_start route=/api/v1/pair/start status=200 session_ref=id#bbbb2222",
        ]
    )
    res = corr.correlate(corr.parse_mobile_logs(mobile_log), corr.parse_server_logs(server_log), skew_ms=2000)
    assert res["summary"]["ambiguous"] == 1
    assert res["records"][0]["classification"] == "AMBIGUOUS"
    assert len(res["records"][0]["server_lines"]) == 2


def test_lost_response_and_origin_mismatch():
    server_id = "michi_zima_real"
    wrong_origin = corr.compute_mobile_origin_id("michi_other_server")
    good_origin = corr.compute_mobile_origin_id(server_id)
    mobile_log = "\n".join(
        [
            f"2026-12-07T12:01:00.000Z I MichiInterop: op=op3 phase=HOME_REQUEST_SENT modality=HOME_MEMBERSHIP result=FAILED origin={good_origin} method=POST path=/api/v1/home/enrollment/request",
            f"2026-12-07T12:01:02.000Z I MichiInterop: op=op4 phase=PIN_START modality=PIN result=COMPLETED origin={wrong_origin} method=POST path=/api/v1/pair/start status=200",
        ]
    )
    server_log = "\n".join(
        [
            "2026-12-07T12:01:00.120Z INFO michi_pairing_boundary: phase=home_request route=/api/v1/home/enrollment/request status=202 request_ref=id#99887766",
            "2026-12-07T12:01:02.050Z INFO michi_pairing_boundary: phase=pin_start route=/api/v1/pair/start status=200 session_ref=id#12345678",
        ]
    )
    res = corr.correlate(
        corr.parse_mobile_logs(mobile_log),
        corr.parse_server_logs(server_log),
        skew_ms=1000,
        server_michi_id=server_id,
    )
    assert res["records"][0]["classification"] == "MATCHED_RESPONSE_LOST"
    assert res["records"][1]["classification"] == "ORIGIN_MISMATCH"
    assert res["first_failure"]["classification"] == "MATCHED_RESPONSE_LOST"


def test_cli_json_invocation():
    with tempfile.TemporaryDirectory() as tmp:
        p = pathlib.Path(tmp)
        m = p / "mobile.log"
        s = p / "server.log"
        m.write_text(
            "2026-12-07T12:02:00.000Z I MichiInterop: op=op9 phase=PIN_START modality=PIN result=COMPLETED method=POST path=/api/v1/pair/start status=200\n",
            encoding="utf-8",
        )
        s.write_text(
            "2026-12-07T12:02:00.080Z INFO michi_pairing_boundary: phase=pin_start route=/api/v1/pair/start status=200 session_ref=id#cafebabe\n",
            encoding="utf-8",
        )
        out = subprocess.check_output(
            [
                sys.executable,
                str(ROOT / "scripts" / "correlate_pairing_diagnostics.py"),
                "--mobile-log",
                str(m),
                "--server-log",
                str(s),
                "--json",
            ],
            text=True,
        )
        parsed = json.loads(out)
        assert parsed["summary"]["matched"] == 1
        assert parsed["first_failure"] is None


if __name__ == "__main__":
    test_origin_hash_matches_mobile_pairing_diagnostics()
    test_clean_pin_and_home_correlation_with_clock_offset()
    test_concurrent_sessions_flagged_ambiguous()
    test_lost_response_and_origin_mismatch()
    test_cli_json_invocation()
    print("PASS K22 I03 pairing diagnostics correlator: 5/5 tests passed")
