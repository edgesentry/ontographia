"""Tests for the tracked Rust/Python source file size limit."""

from __future__ import annotations

import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
SCRIPT = ROOT / "scripts" / "check_file_size.py"


def _git(repo: Path, *args: str) -> None:
    subprocess.run(
        ["git", "-C", str(repo), *args],
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        check=True,
    )


def _init_repo(tmp_path: Path) -> Path:
    repo = tmp_path / "repo"
    repo.mkdir()
    _git(repo, "init")
    return repo


def _write_lines(path: Path, count: int, trailing_newline: bool = True) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    text = "\n".join(f"line {index}" for index in range(count))
    if trailing_newline:
        text += "\n"
    path.write_text(text, encoding="utf-8")


def _add(repo: Path, path: Path) -> None:
    _git(repo, "add", path.relative_to(repo).as_posix())


def _run_check(repo: Path) -> subprocess.CompletedProcess[str]:
    return subprocess.run(
        [sys.executable, str(SCRIPT), "--root", str(repo)],
        capture_output=True,
        text=True,
        check=False,
    )


def test_800_line_rust_and_python_files_pass(tmp_path: Path) -> None:
    repo = _init_repo(tmp_path)
    rust = repo / "src" / "lib.rs"
    python = repo / "pkg" / "module.py"
    _write_lines(rust, 800)
    _write_lines(python, 800)
    _add(repo, rust)
    _add(repo, python)

    result = _run_check(repo)

    assert result.returncode == 0, result.stderr


def test_801_line_rust_file_fails(tmp_path: Path) -> None:
    repo = _init_repo(tmp_path)
    rust = repo / "src" / "lib.rs"
    _write_lines(rust, 801)
    _add(repo, rust)

    result = _run_check(repo)

    assert result.returncode != 0
    assert "src/lib.rs" in result.stderr
    assert "801" in result.stderr


def test_801_line_python_file_fails(tmp_path: Path) -> None:
    repo = _init_repo(tmp_path)
    python = repo / "pkg" / "module.py"
    _write_lines(python, 801)
    _add(repo, python)

    result = _run_check(repo)

    assert result.returncode != 0
    assert "pkg/module.py: 801 lines" in result.stderr


def test_801_line_other_extension_passes(tmp_path: Path) -> None:
    repo = _init_repo(tmp_path)
    markdown = repo / "docs" / "long.md"
    _write_lines(markdown, 801)
    _add(repo, markdown)

    result = _run_check(repo)

    assert result.returncode == 0, result.stderr


def test_untracked_801_line_python_file_passes(tmp_path: Path) -> None:
    repo = _init_repo(tmp_path)
    python = repo / "pkg" / "untracked.py"
    _write_lines(python, 801)

    result = _run_check(repo)

    assert result.returncode == 0, result.stderr


def test_multiple_offenders_are_all_named_with_counts(tmp_path: Path) -> None:
    repo = _init_repo(tmp_path)
    rust = repo / "src" / "lib.rs"
    python = repo / "pkg" / "module.py"
    _write_lines(rust, 801)
    _write_lines(python, 802)
    _add(repo, rust)
    _add(repo, python)

    result = _run_check(repo)

    assert result.returncode != 0
    assert "pkg/module.py: 802 lines" in result.stderr
    assert "src/lib.rs: 801 lines" in result.stderr


def test_801_line_file_without_trailing_newline_fails(tmp_path: Path) -> None:
    repo = _init_repo(tmp_path)
    rust = repo / "src" / "lib.rs"
    _write_lines(rust, 801, trailing_newline=False)
    _add(repo, rust)

    result = _run_check(repo)

    assert result.returncode != 0
    assert "src/lib.rs: 801 lines" in result.stderr


def test_real_repository_passes() -> None:
    result = subprocess.run(
        [sys.executable, str(SCRIPT), "--root", str(ROOT)],
        capture_output=True,
        text=True,
        check=False,
    )

    assert result.returncode == 0, result.stderr
