#!/usr/bin/env python3
"""Run the deterministic rendering benchmark and summarize measured frame times."""
import argparse
import csv
import datetime
import json
import math
import os
from pathlib import Path
import subprocess
import sys


def summarize(path):
    groups = {}
    with path.open() as file:
        for row in csv.DictReader(file):
            if row['phase'] in ('idle', 'walk', 'turn', 'return'):
                groups.setdefault(row['phase'], []).append(float(row['frame_ms']))
    result = {}
    for phase, samples in groups.items():
        samples.sort()
        rank = lambda p: samples[max(0, math.ceil(len(samples) * p) - 1)]
        result[phase] = dict(frames=len(samples), mean_ms=sum(samples)/len(samples),
                             p50_ms=rank(.5), p95_ms=rank(.95), p99_ms=rank(.99), max_ms=samples[-1])
    if set(result) != {'idle', 'walk', 'turn', 'return'}:
        raise RuntimeError('incomplete benchmark phases')
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--suite', action='store_true', help='run baseline, far, trees, voxels, then baseline again')
    parser.add_argument('--output', type=Path, help='new output directory')
    parser.add_argument('--asset-root', type=Path, help='directory containing an alternate assets folder')
    parser.add_argument('--skip-build', action='store_true', help='use an already built release binary')
    args = parser.parse_args()
    root = Path(__file__).resolve().parents[1]
    output = (args.output or Path('/tmp') / ('bevy-benchmark-' + datetime.datetime.now().strftime('%Y%m%d-%H%M%S') + f'-{os.getpid()}')).resolve()
    output.mkdir(parents=True, exist_ok=False)
    if not args.skip_build:
        subprocess.run(['cargo', 'build', '--release', '--features', 'tracy', '--offline'], cwd=root, check=True)
    runs = [('baseline', (0, 0, 0))]
    if args.suite:
        runs += [('far', (1, 0, 0)), ('trees', (0, 1, 0)), ('voxels', (0, 0, 1)), ('baseline-repeat', (0, 0, 0))]
    report = {'version': 1, 'runs': {}}
    for label, flags in runs:
        env = os.environ.copy()
        env.pop('BEVY_PROFILE_CSV', None)
        env['BEVY_ASSET_ROOT'] = str(args.asset_root.resolve() if args.asset_root else root)
        env.update(BEVY_BENCHMARK='1', BEVY_BENCHMARK_CSV=str(output / f'{label}.csv'))
        for name, value in zip(('FAR', 'TREES', 'VOXELS'), flags):
            env[f'BEVY_PROFILE_SKIP_{name}'] = str(value)
        print(f'Running {label}; automatic map, warmup and route. Output: {output}', flush=True)
        with (output / f'{label}.log').open('x') as log:
            result = subprocess.run([str(root / 'target/release/bevy_game')], cwd=root,
                                    env=env, stdout=log, stderr=subprocess.STDOUT, timeout=360)
        log_text = (output / f'{label}.log').read_text()
        if result.returncode or 'BENCHMARK complete' not in log_text:
            raise RuntimeError(f'{label} failed or was interrupted; inspect {output / (label + ".log")}')
        report['runs'][label] = {'flags': flags, 'phases': summarize(output / f'{label}.csv')}
        (output / 'summary.json').write_text(json.dumps(report, indent=2) + '\n')
        for phase, stats in report['runs'][label]['phases'].items():
            print(f"  {phase}: mean {stats['mean_ms']:.2f} ms, p95 {stats['p95_ms']:.2f} ms")
    print(f'Completed. Results: {output / "summary.json"}')


if __name__ == '__main__':
    try:
        main()
    except KeyboardInterrupt:
        print('Benchmark interrupted; incomplete results are not valid.', file=sys.stderr)
        sys.exit(130)
    except (RuntimeError, subprocess.SubprocessError, OSError) as error:
        print(f'Benchmark failed: {error}', file=sys.stderr)
        sys.exit(1)
