#!/usr/bin/env python3
"""Measure how long a save, an import and the first start take.

  scripts/save-speed.py target/release/gesso
  scripts/save-speed.py NEW --versus OLD --rounds 3 --json rounds.json

Every save is on the disk before the answer comes, so these numbers say more about
the drive than about the processor. 300 saves of one page after each other, then a
WordPress export through the importer. Only the standard library, macOS or Linux,
and nothing but 127.0.0.1.
"""
import argparse, json, os, platform, statistics, tempfile, time

from footprint import API, Run, free_port


def measure(binary, posts):
    with tempfile.TemporaryDirectory() as folder:
        run = Run(os.path.abspath(binary), 3, free_port(4877), 0, folder)
        try:
            run.seed()
            took = []
            for i in range(300):
                began = time.perf_counter()
                run.owner.call('PATCH', f'{API}/pages/{run.home}', {'title': f'Garden {i}'})
                took.append((time.perf_counter() - began) * 1000)
            took.sort()
            began = time.perf_counter()
            run.import_('import', posts, 0)
            return {'save, median': took[150], 'save, 95 %': took[285],
                    f'import {posts} posts': (time.perf_counter() - began) * 1000,
                    'first start': run.first[0] * 1000}
        finally:
            run.server.stop()


def main():
    args = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    args.add_argument('binary')
    args.add_argument('--versus', help='another binary, measured in turns with the first')
    args.add_argument('--posts', type=int, default=1000, help='how many to import')
    args.add_argument('--rounds', type=int, default=3)
    args.add_argument('--json', help='write every round into this file too')
    args = args.parse_args()
    binaries = [args.binary] + ([args.versus] if args.versus else [])
    found = {binary: [] for binary in binaries}
    for turn in range(args.rounds):
        for binary in binaries if turn % 2 == 0 else reversed(binaries):
            found[binary].append(measure(binary, args.posts))
    if args.json:
        with open(args.json, 'w') as out:
            json.dump({'date': time.strftime('%Y-%m-%dT%H:%M:%SZ', time.gmtime()), 'system': f'{platform.system()} {platform.release()} {platform.machine()}',
                       'rounds': {binary: rounds for binary, rounds in found.items()}}, out, indent=1)
    print(f'{platform.system()} {platform.machine()}, {time.strftime("%Y-%m-%d")}, median of {args.rounds}\n')
    print('| | ' + ' | '.join(['new', 'old'][:len(binaries)]) + ' |\n| --- |' + ' ---: |' * len(binaries))
    for name in found[args.binary][0]:
        middle = [statistics.median(one[name] for one in found[binary]) for binary in binaries]
        print(f'| {name} | ' + ' | '.join(f'{ms:.2f} ms' if ms < 100 else f'{ms:.0f} ms' for ms in middle) + ' |')


if __name__ == '__main__':
    main()
