#!/usr/bin/env python3
"""Capture the running game with Instruments; does not launch or modify the game."""
import argparse
import datetime as dt
import json
import os
from pathlib import Path
import shlex
import subprocess
import sys
import time


def positive(value):
    number = int(value)
    if number <= 0:
        raise argparse.ArgumentTypeError("must be positive")
    return number


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--pid", type=positive, help="game PID; otherwise detect a single bevy_game process")
    parser.add_argument("--seconds", type=positive, default=15)
    parser.add_argument("--delay", type=int, default=5, help="seconds to return focus to the game")
    parser.add_argument("--output", type=Path, help="new .trace path; defaults to a unique path in /tmp")
    parser.add_argument("--dry-run", action="store_true", help="print the command without recording or creating files")
    args = parser.parse_args()
    if sys.platform != "darwin":
        parser.error("Metal System Trace requires macOS and Xcode Instruments")
    if args.delay < 0:
        parser.error("--delay cannot be negative")
    if args.pid is None:
        found = subprocess.run(["pgrep", "-x", "bevy_game"], text=True, capture_output=True)
        if found.returncode not in (0, 1):
            parser.error("could not find the game process; pass --pid explicitly")
        pids = found.stdout.split()
        if len(pids) != 1:
            parser.error(f"expected one running bevy_game process, found {len(pids)}; start the game or pass --pid")
        args.pid = int(pids[0])
    try:
        os.kill(args.pid, 0)
    except OSError as error:
        parser.error(f"cannot access target PID {args.pid}: {error}")
    stamp = dt.datetime.now().strftime("%Y%m%d-%H%M%S")
    output = (args.output or Path(f"/tmp/bevy-metal-{stamp}-{os.getpid()}.trace")).expanduser().resolve()
    metadata = output.with_suffix(".json")
    if output.suffix != ".trace" or not output.parent.is_dir():
        parser.error("output must be a .trace path in an existing directory")
    if output.exists() or metadata.exists():
        parser.error("output or its metadata already exists; choose a fresh filename")
    command = ["xcrun", "xctrace", "record", "--template", "Metal System Trace", "--attach", str(args.pid),
               "--time-limit", f"{args.seconds}s", "--output", str(output)]
    print(shlex.join(command), flush=True)
    if args.dry_run:
        return 0
    print(f"Recording starts after {args.delay}s; return to the game. Duration: {args.seconds}s.", flush=True)
    print("After the time limit, Instruments still needs time to finalize the trace. "
          "Do not press Ctrl-C; wait for Saved. Finalization may take several minutes.", flush=True)
    details = {"template": "Metal System Trace", "pid": args.pid, "duration_s": args.seconds,
               "delay_s": args.delay, "output": str(output), "command": command}
    with metadata.open("x") as report:
        report.write(json.dumps(details, indent=2) + "\n")
        report.flush()
        try:
            time.sleep(args.delay)
            details["started_utc"] = dt.datetime.now(dt.timezone.utc).isoformat()
            result = subprocess.run(command, check=False)
            code = result.returncode
        except KeyboardInterrupt:
            code = 130
        except OSError as error:
            details["error"] = str(error)
            code = 1
        details["finished_utc"] = dt.datetime.now(dt.timezone.utc).isoformat()
        details["exit_code"] = code
        details["trace_exists"] = output.exists()
        report.seek(0)
        report.truncate()
        report.write(json.dumps(details, indent=2) + "\n")
    if code == 0 and output.exists():
        print(f"Saved: {output}\nMetadata: {metadata}")
    else:
        print(f"Capture did not finish successfully; inspect terminal output and {metadata}", file=sys.stderr)
        code = code or 1
    return code


if __name__ == "__main__":
    raise SystemExit(main())
