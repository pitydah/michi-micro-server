#!/usr/bin/env python3
"""Assemble ordered classic-script sources without changing execution semantics.
The checked-in static/app.js remains the sole shipped script. Source partitions
share a global lexical scope intentionally; they are not yet isolated ES modules.
"""
import argparse
from pathlib import Path
import tempfile

ROOT = Path(__file__).resolve().parents[1]
SOURCE = ROOT / 'crates/michi-api/webui-js'
TARGET = ROOT / 'crates/michi-api/static/app.js'
ORDER = (
    '01-api.js', '02-session-locale.js', '03-state-ui.js', '04-shell-lifecycle.js',
    '05-live-status.js', '06-library.js', '07-playback.js', '07b-playback-transport.js',
    '08-link.js', '08b-link-msh-access.js', '08c-link-pin-diag.js',
    '09-playlists-history.js', '10-rooms-sources.js',
    '11a-sha256.js', '11-sync-handoff.js', '11b-discovery-receivers.js',
    '12a-settings-finder.js', '12-settings.js', '12b-settings-peers.js',
    '13-services.js', '14-chains.js', '15-startup-actions.js',
)


def assemble(source):
    entries = {p.name: p for p in source.iterdir() if p.suffix == '.js'}
    if set(entries) != set(ORDER) or len(ORDER) != len(set(ORDER)):
        raise ValueError('JS module inventory differs from ordered manifest')
    parts = []
    for name in ORDER:
        path = entries[name]
        if not path.is_file() or path.is_symlink():
            raise ValueError(f'Invalid JS source: {name}')
        data = path.read_bytes()
        if not data.strip() or not data.endswith(b'\n') or b'\r' in data:
            raise ValueError(f'Invalid source boundary: {name}')
        data.decode('utf-8', errors='strict')
        parts.append(data)
    return b''.join(parts)


def verify(source, target):
    if target.read_bytes() != assemble(source):
        raise ValueError('Distributed JS is stale; regenerate from ordered sources')


def self_test():
    # Verify rejection rather than silently repairing a drifted bundle.
    with tempfile.TemporaryDirectory() as d:
        root = Path(d); source = root / 'source'; source.mkdir(); target = root / 'app.js'
        for name in ORDER:
            (source / name).write_bytes(f'// {name}\n'.encode())
        target.write_bytes(assemble(source)); verify(source, target)
        def reject(check):
            try:
                check()
            except (ValueError, UnicodeError):
                return
            raise AssertionError('Invalid bundle accepted')
        target.write_bytes(b'// stale\n'); reject(lambda: verify(source, target))
        extra = source / 'extra.js'; extra.write_bytes(b'// extra\n'); reject(lambda: assemble(source)); extra.unlink()
        part = source / ORDER[0]; before = part.read_bytes(); part.unlink(); reject(lambda: assemble(source))
        part.write_bytes(b''); reject(lambda: assemble(source))
        part.write_bytes(b'// no newline'); reject(lambda: assemble(source))
        part.write_bytes(b'// CRLF\r\n'); reject(lambda: assemble(source))
        part.write_bytes(b'\xff\n'); reject(lambda: assemble(source))
        part.unlink(); part.symlink_to(source / ORDER[1]); reject(lambda: assemble(source)); part.unlink()
        part.write_bytes(before); target.write_bytes(assemble(source)); verify(source, target)
    print('PASS: 8 negative cases; ordered assembly restored')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument('--check', action='store_true')
    mode.add_argument('--self-test', action='store_true')
    args = parser.parse_args()
    if args.self_test:
        self_test(); return
    try:
        if args.check:
            verify(SOURCE, TARGET)
            print(f'PASS: {len(ORDER)} ordered JS sources exactly match distributed app.js')
            self_test()
        else:
            TARGET.write_bytes(assemble(SOURCE))
            print(f'Assembled app.js from {len(ORDER)} ordered sources')
    except (OSError, ValueError) as e:
        raise SystemExit(str(e)) from e


if __name__ == '__main__':
    main()
