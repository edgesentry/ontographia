#!/usr/bin/env python3
"""Fail when tracked Rust or Python source files exceed 800 lines."""

from __future__ import annotations

import argparse
import os
import subprocess
import sys
from pathlib import Path

LIMIT = 800
CHECKED_SUFFIXES = (b".rs", b".py")


def _git_stdout(cwd: Path, args: list[str]) -> bytes | None:
    try:
        proc = subprocess.run(
            ["git", "-C", str(cwd), *args],
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            check=False,
        )
    except OSError as exc:
        print(f"check_file_size.py: error: failed to run git: {exc}", file=sys.stderr)
        return None

    if proc.returncode != 0:
        detail = proc.stderr.decode("utf-8", errors="replace").strip()
        if detail:
            print(f"check_file_size.py: error: git failed: {detail}", file=sys.stderr)
        else:
            print(
                f"check_file_size.py: error: git exited with status {proc.returncode}",
                file=sys.stderr,
            )
        return None
    return proc.stdout


def _line_count(data: bytes) -> int:
    return data.count(b"\n") + (1 if data and not data.endswith(b"\n") else 0)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description="Check tracked Rust and Python files against the 800-line limit."
    )
    parser.add_argument(
        "--root",
        type=Path,
        default=Path.cwd(),
        help="directory inside the repository to check (default: current directory)",
    )
    args = parser.parse_args(argv)

    root_output = _git_stdout(args.root, ["rev-parse", "--show-toplevel"])
    if root_output is None:
        return 2
    root = Path(root_output.decode("utf-8", errors="replace").strip())

    listing = _git_stdout(root, ["ls-files", "-z"])
    if listing is None:
        return 2

    offenders: list[tuple[str, int]] = []
    for raw_path in listing.split(b"\0"):
        if not raw_path or not raw_path.endswith(CHECKED_SUFFIXES):
            continue
        rel_path = os.fsdecode(raw_path)
        try:
            data = (root / rel_path).read_bytes()
        except OSError as exc:
            print(
                f"check_file_size.py: error: failed to read {rel_path}: {exc}",
                file=sys.stderr,
            )
            return 2
        count = _line_count(data)
        if count > LIMIT:
            offenders.append((rel_path, count))

    if offenders:
        for rel_path, count in sorted(offenders):
            print(f"{rel_path}: {count} lines", file=sys.stderr)
        return 1

    print(f"OK: tracked Rust and Python files are at most {LIMIT} lines")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
