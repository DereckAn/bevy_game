#!/usr/bin/env python3
"""Run the deterministic rendering benchmark and summarize measured frame times."""
import argparse
import csv
import datetime
import json
import math
import os
from pathlib import Path
import re
import subprocess
import sys
import time


def summarize(path):
    groups = {}
    with path.open() as file:
        for row in csv.DictReader(file):
            if row['phase'] in ('idle', 'walk', 'turn', 'return'):
                groups.setdefault(row['phase'], []).append(row)
    result = {}
    for phase, rows in groups.items():
        samples = sorted(float(row['frame_ms']) for row in rows)
        queued = [int(row['queued']) for row in rows]
        rank = lambda p: samples[max(0, math.ceil(len(samples) * p) - 1)]
        result[phase] = dict(frames=len(samples), mean_ms=sum(samples)/len(samples),
                             p50_ms=rank(.5), p95_ms=rank(.95), p99_ms=rank(.99), max_ms=samples[-1],
                             over_16_7_ms_share=sum(ms > 16.7 for ms in samples)/len(samples),
                             over_33_3_ms_share=sum(ms > 33.3 for ms in samples)/len(samples),
                             queued_max=max(queued), queued_end=queued[-1],
                             chunks_end=int(rows[-1]['chunks']))
    if set(result) != {'idle', 'walk', 'turn', 'return'}:
        raise RuntimeError('incomplete benchmark phases')
    return result


def run_game(command, timeout_s, **options):
    """Run the game; return its exit code, peak memory in bytes and whether rustc ran meanwhile."""
    if pids_of('bevy_game'):
        raise RuntimeError('another bevy_game is running; both runs would be invalid')
    compiler_ran = False
    process = subprocess.Popen(command, **options)
    deadline = time.monotonic() + timeout_s
    try:
        while True:
            pid, status, usage = os.wait4(process.pid, os.WNOHANG)
            if pid:
                break
            if time.monotonic() > deadline:
                raise RuntimeError(f'no result after {timeout_s} s')
            if pids_of('bevy_game') - {process.pid}:
                raise RuntimeError('another bevy_game started during the run')
            compiler_ran = compiler_ran or bool(pids_of('rustc'))
            time.sleep(1)
    except BaseException:
        process.kill()
        raise
    process.returncode = os.waitstatus_to_exitcode(status)
    # ru_maxrss is in bytes on macOS and in KiB on Linux.
    return process.returncode, usage.ru_maxrss * (1 if sys.platform == 'darwin' else 1024), compiler_ran


def output_of(*command, cwd=None):
    return subprocess.run(command, cwd=cwd, text=True, capture_output=True, check=True).stdout.strip()


def code_version(root):
    return {'commit': output_of('git', 'rev-parse', 'HEAD', cwd=root),
            'uncommitted_changes': bool(output_of('git', 'status', '--porcelain', cwd=root))}


def power_source():
    """'AC Power' or 'Battery Power'; None where it cannot be read."""
    if sys.platform != 'darwin':
        return None
    match = re.search(r"drawing from '(.+)'", output_of('pmset', '-g', 'batt'))
    return match and match[1]


def pids_of(process):
    return {int(pid) for pid in subprocess.run(['pgrep', '-x', process], text=True, capture_output=True).stdout.split()}


def read_log(text):
    """Reject a run that logged errors; otherwise return the conditions it was measured in."""
    text = re.sub(r'\x1b\[[0-9;]*m', '', text)
    errors = [line for line in text.splitlines() if ' ERROR ' in line or 'panicked at' in line]
    if errors:
        raise RuntimeError(f'the game logged {len(errors)} error(s), first: {errors[0][:300]}')
    if 'BENCHMARK complete' not in text:
        raise RuntimeError('the route did not finish')
    measured = text[text.index('BENCHMARK phase=idle'):]
    windows = re.findall(r'PROFILE window: pixels=(\S+) .*focused=(true|false)', measured)
    return {'scene': re.search(r'BENCHMARK scene=(\w+)', text)[1],
            'load_s': float(re.search(r'BENCHMARK loaded_s=([\d.]+)', text)[1]),
            'display_hz': [float(hz) for hz in re.findall(r'BENCHMARK display_hz=([\d.]+)', text)],
            'resolutions': sorted({pixels for pixels, _ in windows}),
            # An offscreen run has no window.
            'focused_share': sum(focused == 'true' for _, focused in windows) / len(windows) if windows else None}


def is_display_limited(mean_ms, display_hz):
    """Single frames can be shorter, but the average rate stops at the display's:
    there a cheaper scene measures the same."""
    return any(abs(mean_ms * hz / 1000 - 1) < 0.03 for hz in display_hz)


def warnings_for(conditions, phases):
    warnings = []
    if conditions['power'] == 'Battery Power':
        warnings.append('running on battery')
    if conditions['focused_share'] is not None and conditions['focused_share'] < 1:
        warnings.append(f"window focused in only {conditions['focused_share']:.0%} of samples")
    if len(conditions['resolutions']) > 1:
        warnings.append(f"resolution changed: {conditions['resolutions']}")
    if conditions['compiler_ran']:
        warnings.append('a Rust build was running')
    if conditions['focused_share'] is not None:
        limited = [name for name, stats in phases.items()
                   if is_display_limited(stats['mean_ms'], conditions['display_hz'])]
        if limited:
            warnings.append(f"limited by the display: {', '.join(limited)}; use --offscreen to compare")
    return warnings


def measure(binary, asset_root, output, label, flags=(0, 0, 0), offscreen=True):
    """Run the route once, print its summary and return it. Raises when the run is not valid."""
    env = os.environ.copy()
    env.pop('BEVY_PROFILE_CSV', None)
    env['BEVY_ASSET_ROOT'] = str(asset_root.resolve())
    env.update(BEVY_BENCHMARK='1', BEVY_BENCHMARK_OFFSCREEN=str(int(offscreen)), BEVY_BENCHMARK_CSV=str(output / f'{label}.csv'))
    for name, value in zip(('FAR', 'TREES', 'VOXELS'), flags):
        env[f'BEVY_PROFILE_SKIP_{name}'] = str(value)
    log_path = output / f'{label}.log'
    with log_path.open('x') as log:
        exit_code, peak_memory, compiler_ran = run_game([str(binary)], 360, cwd=asset_root, env=env,
                                                        stdout=log, stderr=subprocess.STDOUT)
    try:
        conditions = read_log(log_path.read_text())
    except RuntimeError as error:
        raise RuntimeError(f'{label}: {error} (exit code {exit_code}; negative: killed from outside); '
                           f'inspect {log_path}') from None
    if exit_code:
        raise RuntimeError(f'{label} exited with code {exit_code}; inspect {log_path}')
    conditions.update(power=power_source(), compiler_ran=compiler_ran)
    phases = summarize(output / f'{label}.csv')
    warnings = warnings_for(conditions, phases)
    for phase, stats in phases.items():
        print(f"  {phase}: median {stats['p50_ms']:.2f} ms, mean {stats['mean_ms']:.2f} ms, p95 {stats['p95_ms']:.2f} ms, "
              f"over 33 ms {stats['over_33_3_ms_share']:.1%}, queue at end {stats['queued_end']}")
    print(f"  loaded in {conditions['load_s']:.0f} s, peak memory {peak_memory / 1e9:.1f} GB")
    for warning in warnings:
        print(f'  WARNING: {warning}', flush=True)
    return {'flags': flags, 'conditions': conditions, 'warnings': warnings,
            'peak_memory_gb': round(peak_memory / 1e9, 2), 'phases': phases}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--suite', action='store_true', help='run baseline, far, trees, voxels, then baseline again')
    parser.add_argument('--output', type=Path, help='new output directory')
    parser.add_argument('--asset-root', type=Path, help='directory containing an alternate assets folder')
    parser.add_argument('--offscreen', action='store_true',
                        help='render to a texture without a window, so the display cannot limit the frame rate')
    parser.add_argument('--tracy', action='store_true', help='build with Tracy, to record a trace; adds its own cost')
    parser.add_argument('--skip-build', action='store_true', help='use an already built release binary')
    args = parser.parse_args()
    root = Path(__file__).resolve().parents[1]
    output = (args.output or root / 'benchmark_results' / (datetime.datetime.now().strftime('%Y%m%d-%H%M%S') + f'-{os.getpid()}')).resolve()
    output.mkdir(parents=True, exist_ok=False)
    if not args.skip_build:
        subprocess.run(['cargo', 'build', '--release', '--features', 'tracy' if args.tracy else 'benchmark', '--offline'], cwd=root, check=True)
    runs = [('baseline', (0, 0, 0))]
    if args.suite:
        runs += [('far', (1, 0, 0)), ('trees', (0, 1, 0)), ('voxels', (0, 0, 1)), ('baseline-repeat', (0, 0, 0))]
    report = {'version': 2, 'tracy': args.tracy, 'offscreen': args.offscreen, 'code': code_version(root), 'runs': {}}
    for label, flags in runs:
        print(f'Running {label}; automatic map, warmup and route. Output: {output}', flush=True)
        report['runs'][label] = measure(root / 'target/release/bevy_game', args.asset_root or root, output, label,
                                        flags, args.offscreen)
        (output / 'summary.json').write_text(json.dumps(report, indent=2) + '\n')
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
