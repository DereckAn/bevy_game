#!/usr/bin/env python3
"""Compare the benchmark of two versions of the game: old, new, new, old."""
import argparse
import datetime
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import time

from run_benchmark import measure, output_of, pids_of

ORDER = ['old-1', 'new-1', 'new-2', 'old-2']
# Two equal runs can agree by chance; below this, never claim a change (docs/benchmark.md).
SMALLEST_REAL_CHANGE = 0.05


def compare(runs):
    """Per phase: medians of each version, change, noise between equal runs, and verdict."""
    result = {}
    for phase in runs['old-1']['phases']:
        old_1, new_1, new_2, old_2 = (runs[label]['phases'][phase]['p50_ms'] for label in ORDER)
        old, new = (old_1 + old_2) / 2, (new_1 + new_2) / 2
        change = new / old - 1
        noise = max(abs(old_1 - old_2) / old, abs(new_1 - new_2) / new)
        if abs(change) <= max(noise, SMALLEST_REAL_CHANGE):
            verdict = 'no clear change'
        else:
            verdict = 'faster' if change < 0 else 'slower'
        result[phase] = {'old_ms': old, 'new_ms': new, 'change': change, 'noise': noise, 'verdict': verdict}
    return result


def comparison_warnings(runs):
    warnings = [f'{label}: {warning}' for label in ORDER for warning in runs[label]['warnings']]
    if len({runs[label]['conditions']['scene'] for label in ORDER}) > 1:
        warnings.append('the scene is different: the change includes what was added to or removed from the map')
    if len({runs[label]['conditions']['power'] for label in ORDER}) > 1:
        warnings.append('the power source changed between runs')
    return warnings


def checkout(root, name, ref):
    """Check out ref in its own worktree. The path is fixed so Cargo can reuse its cache."""
    path = root / 'target/compare' / name
    if path.exists():
        subprocess.run(['git', 'worktree', 'remove', '--force', str(path)], cwd=root, check=True)
    subprocess.run(['git', 'worktree', 'add', '--quiet', '--detach', str(path), ref], cwd=root, check=True)
    return path


def build(source, target, binary):
    """Each version needs its own target: in a shared one Cargo takes the build of one for the other."""
    if 'BEVY_BENCHMARK_OFFSCREEN' not in (source / 'src/core/mod.rs').read_text():
        raise RuntimeError(f'{source.name}: this version has no offscreen benchmark; merge main into it first')
    subprocess.run(['cargo', 'build', '--release', '--features', 'benchmark', '--offline'], cwd=source,
                   env=os.environ | {'CARGO_TARGET_DIR': str(target)}, check=True)
    shutil.copy2(target / 'release/bevy_game', binary)


def wait_for_free_machine():
    if pids_of('rustc') or pids_of('bevy_game'):
        print('Waiting for a Rust build or another game to finish...', flush=True)
        while pids_of('rustc') or pids_of('bevy_game'):
            time.sleep(5)


def measure_undisturbed(binary, source, output, label):
    """A Rust build makes a run useless, so measure once more when there was one."""
    wait_for_free_machine()
    run = measure(binary, source, output, label)
    if run['conditions']['compiler_ran']:
        print(f'Repeating {label}: a Rust build ran during it', flush=True)
        wait_for_free_machine()
        run = measure(binary, source, output, f'{label}-repeat')
    return run


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('old', help='commit, branch or tag')
    parser.add_argument('new', nargs='?', help='commit, branch or tag; default: the working tree as it is now')
    args = parser.parse_args()
    root = Path(__file__).resolve().parents[1]
    commits = {'old': output_of('git', 'rev-parse', '--verify', f'{args.old}^{{commit}}', cwd=root),
               'new': args.new and output_of('git', 'rev-parse', '--verify', f'{args.new}^{{commit}}', cwd=root)}
    output = root / 'benchmark_results' / datetime.datetime.now().strftime('compare-%Y%m%d-%H%M%S')
    output.mkdir(parents=True)
    report = {'versions': {name: commit or 'working tree' for name, commit in commits.items()}, 'runs': {}}
    sources = {}
    wait_for_free_machine()
    try:
        for name, commit in commits.items():
            sources[name] = checkout(root, name, commit) if commit else root
            print(f"Building {name}: {report['versions'][name]}", flush=True)
            target = root / 'target' if sources[name] == root else root / 'target/compare' / f'{name}-target'
            build(sources[name], target, output / f'bevy_game-{name}')
        for label in ORDER:
            name = label.split('-')[0]
            print(f'Running {label}', flush=True)
            report['runs'][label] = measure_undisturbed(output / f'bevy_game-{name}', sources[name], output, label)
            (output / 'comparison.json').write_text(json.dumps(report, indent=2) + '\n')
    finally:
        for name, source in sources.items():
            if source != root:
                subprocess.run(['git', 'worktree', 'remove', '--force', str(source)], cwd=root)
    report['phases'] = compare(report['runs'])
    report['warnings'] = comparison_warnings(report['runs'])
    (output / 'comparison.json').write_text(json.dumps(report, indent=2) + '\n')

    print(f"\n{'median ms':<10}{'old':>8}{'new':>8}{'change':>9}{'noise':>8}")
    for phase, row in report['phases'].items():
        print(f"{phase:<10}{row['old_ms']:>8.2f}{row['new_ms']:>8.2f}{row['change']:>+9.1%}{row['noise']:>8.1%}  {row['verdict']}")
    for title, value in [('memory GB', lambda run: run['peak_memory_gb']),
                         ('load s', lambda run: run['conditions']['load_s']),
                         ('queue end', lambda run: run['phases']['return']['queued_end'])]:
        old_1, new_1, new_2, old_2 = (value(report['runs'][label]) for label in ORDER)
        print(f'{title:<10}old {old_1}, {old_2}  new {new_1}, {new_2}')
    for warning in report['warnings']:
        print(f'WARNING: {warning}')
    print(f'Results: {output / "comparison.json"}')


if __name__ == '__main__':
    try:
        main()
    except KeyboardInterrupt:
        sys.exit(130)
    except (OSError, RuntimeError, subprocess.SubprocessError) as error:
        print(f'Comparison failed: {error}', file=sys.stderr)
        sys.exit(1)
