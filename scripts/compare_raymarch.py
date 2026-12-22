#!/usr/bin/env python3
"""Compare a reference far-terrain shader with the working shader in ABBA order."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument('--reference', required=True, type=Path)
    p.add_argument('--output', required=True, type=Path)
    args = p.parse_args()
    root = Path(__file__).resolve().parents[1]
    before = args.reference.read_bytes()
    after = (root / 'assets/shaders/far_terrain.wgsl').read_bytes()
    if before == after:
        p.error('reference and working shader are identical')
    output = args.output.resolve()
    output.mkdir(parents=True, exist_ok=False)
    for name, shader in [('old', before), ('new', after)]:
        shutil.copytree(root / 'assets', output / name / 'assets')
        (output / name / 'assets/shaders/far_terrain.wgsl').write_bytes(shader)
    subprocess.run(['cargo', 'build', '--offline', '--release', '--features', 'benchmark'], cwd=root, check=True)
    report = {'order': ['old-1', 'new-1', 'new-2', 'old-2'],
              'shader_sha256': {k: hashlib.sha256(v).hexdigest() for k,v in [('old',before),('new',after)]},
              'binary_sha256': hashlib.sha256((root / 'target/release/bevy_game').read_bytes()).hexdigest(),
              'runs': {}}
    env = os.environ.copy()
    env['BEVY_BENCHMARK_REQUIRE_FOCUS'] = '1'
    for label in report['order']:
        print(f'Comparison {label}', flush=True)
        subprocess.run([sys.executable, str(root / 'scripts/run_benchmark.py'), '--skip-build',
                        '--asset-root', str(output / label.split('-')[0]),
                        '--output', str(output / label)], check=True, cwd=root, env=env)
        folder = output / label
        lines = (folder / 'baseline.log').read_text().splitlines()
        measured = False
        windows = set()
        for line in lines:
            if 'BENCHMARK phase=idle' in line:
                measured = True
            if measured and 'PROFILE window: pixels=' in line:
                windows.add(line.split('PROFILE window: ')[1])
        errors = [s for s in lines if 'ERROR' in s or 'panicked' in s]
        if errors:
            raise RuntimeError(f'{label} logged errors: {errors[:2]}')
        report['runs'][label] = {'window_samples': sorted(windows),
                                'phases': json.loads((folder / 'summary.json').read_text())['runs']['baseline']['phases']}
        (output / 'comparison.json').write_text(json.dumps(report, indent=2) + '\n')
    conditions = [r['window_samples'] for r in report['runs'].values()]
    report['consistent_sampled_window_conditions'] = all(len(c) == 1 and c == conditions[0] for c in conditions)
    (output / 'comparison.json').write_text(json.dumps(report, indent=2) + '\n')
    print(f'Complete: {output / "comparison.json"}; consistent sampled window conditions: {report["consistent_sampled_window_conditions"]}')


if __name__ == '__main__':
    try:
        main()
    except KeyboardInterrupt:
        sys.exit(130)
    except (OSError, RuntimeError, subprocess.SubprocessError) as error:
        print(f'Comparison failed: {error}', file=sys.stderr)
        sys.exit(1)
