#!/usr/bin/env python3
"""Assemble the shipped CSS byte-for-byte in the audited cascade order.
No build-time dependency for the Rust server; the generated file stays tracked.
"""
from pathlib import Path
import argparse
ROOT=Path(__file__).resolve().parents[1]
SOURCE=ROOT/'crates/michi-api/webui-css'
TARGET=ROOT/'crates/michi-api/static/styles.css'
ORDER=('01-foundation.css','02-settings-devices.css','03-responsive-compat.css',
       '04-fluent-icons.css','05-system-settings.css','06-quiet-hifi-shell.css',
       '07-music-settings-index.css','08-device-service-panels.css','09-accessibility.css')

def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--check',action='store_true')
    args=parser.parse_args()
    if set(p.name for p in SOURCE.glob('*.css'))!=set(ORDER):
        raise SystemExit('CSS module inventory differs from the ordered manifest')
    assembled=b''.join((SOURCE/name).read_bytes() for name in ORDER)
    if args.check:
        if TARGET.read_bytes()!=assembled:
            raise SystemExit('Distributed CSS is stale; regenerate from the ordered modules')
        print('PASS: 9 ordered CSS modules exactly match distributed stylesheet')
    else:
        TARGET.write_bytes(assembled)
        print('Assembled CSS from 9 ordered modules')
if __name__=='__main__':main()
