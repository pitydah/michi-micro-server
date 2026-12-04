"""Offline real Chromium controls; simulated media/API, not live-server E2E."""
import subprocess
import sys
from pathlib import Path

ROOT=Path(__file__).resolve().parents[2]

def test_transport_actions():
    """K18-FF-TRANSPORT-001 K18-FF-TRANSPORT-002 K18-FF-TRANSPORT-003 K18-FF-TRANSPORT-004"""
    subprocess.run([sys.executable, str(ROOT/'scripts/test_webui_qh_design_browser.py')], cwd=ROOT, check=True)

def test_page_actions():
    """K18-FF-PAGE-001 K18-FF-PAGE-002"""
    subprocess.run([sys.executable, str(ROOT/'scripts/test_webui_qh_refinement_browser.py')], cwd=ROOT, check=True)
