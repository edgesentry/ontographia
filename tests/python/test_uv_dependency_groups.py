"""Guard the uv dependency-group surface and the Docker-only LiteLLM start path.

No network; parses local files only. Two concerns:

- ``--group`` references in scripts/ and docs/ must match pyproject.toml
  ``[dependency-groups]`` (only ``dev`` is defined; the ``litellm`` group was
  removed — the local proxy now runs through the pinned Docker image).
- The LiteLLM proxy must not resolve through uv: no ``litellm``/``orjson`` in
  uv.lock, no ``uv run`` in start.sh, and no ``--group litellm`` in CI.

Distinct from the ``ontographia[llm]`` package extra, which is unrelated.
"""

from __future__ import annotations

import re
import tomllib
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parents[2]

# Matches: --group NAME, --group=NAME (uv CLI forms).
_GROUP_REF = re.compile(
    r"--group(?:=|\s+)([A-Za-z0-9][A-Za-z0-9._-]*)",
)

# Pinned LiteLLM image: tag v1.106.5 plus a 64-hex-char sha256 digest.
_PINNED_IMAGE = re.compile(r"ghcr\.io/berriai/litellm:v1\.106\.5@sha256:[0-9a-f]{64}")

# Directories to scan (issue #108).
_SCAN_DIRS = ("scripts", "docs")


def _pyproject() -> dict:
    return tomllib.loads((ROOT / "pyproject.toml").read_text(encoding="utf-8"))


def _lock_packages() -> dict[str, dict]:
    data = tomllib.loads((ROOT / "uv.lock").read_text(encoding="utf-8"))
    packages = data.get("package")
    if not isinstance(packages, list):
        pytest.fail("[[package]] entries missing or invalid in uv.lock")
    return {pkg["name"]: pkg for pkg in packages if isinstance(pkg, dict)}


def _defined_groups() -> set[str]:
    groups = _pyproject().get("dependency-groups") or {}
    if not isinstance(groups, dict):
        pytest.fail("[dependency-groups] missing or invalid in pyproject.toml")
    return set(groups)


_TEXT_SUFFIXES = {
    ".sh",
    ".md",
    ".py",
    ".yml",
    ".yaml",
    ".toml",
    ".txt",
    ".example",
    ".json",
}


def _iter_text_files() -> list[Path]:
    files: list[Path] = []
    for name in _SCAN_DIRS:
        base = ROOT / name
        if not base.is_dir():
            continue
        for path in base.rglob("*"):
            if path.is_file() and path.suffix.lower() in _TEXT_SUFFIXES:
                files.append(path)
    return files


def test_uv_group_refs_exist_in_pyproject() -> None:
    defined = _defined_groups()
    assert defined, "expected at least one [dependency-groups] entry"

    missing: list[str] = []
    for path in _iter_text_files():
        try:
            text = path.read_text(encoding="utf-8")
        except UnicodeDecodeError:
            continue
        for match in _GROUP_REF.finditer(text):
            group = match.group(1)
            if group not in defined:
                rel = path.relative_to(ROOT)
                missing.append(f"{rel}: --group {group}")

    assert not missing, (
        "uv --group references not defined in pyproject.toml "
        f"[dependency-groups] ({sorted(defined)}):\n  "
        + "\n  ".join(missing)
    )


def test_pyproject_has_no_litellm_group() -> None:
    """The litellm dependency group is gone; Docker is the only proxy path."""
    assert "litellm" not in _defined_groups()


def test_lock_has_no_litellm_or_orjson() -> None:
    """uv.lock resolves no litellm (and no orjson, which had open OSV advisories)."""
    packages = _lock_packages()
    assert "litellm" not in packages
    assert "orjson" not in packages


def test_lock_ontographia_has_no_litellm_dev_group() -> None:
    """The ontographia package entry in uv.lock lists no litellm dev group."""
    ontographia = _lock_packages().get("ontographia")
    assert isinstance(ontographia, dict), "ontographia package missing from uv.lock"
    dev_groups = ontographia.get("dev-dependencies") or {}
    assert isinstance(dev_groups, dict), "ontographia [package.dev-dependencies] invalid"
    assert "litellm" not in dev_groups


def test_start_sh_is_docker_only() -> None:
    """start.sh runs the pinned Docker image and never resolves through uv."""
    text = (ROOT / "scripts/litellm/start.sh").read_text(encoding="utf-8")
    assert "uv run" not in text
    assert "--group litellm" not in text
    assert "docker run" in text
    assert _PINNED_IMAGE.search(text), (
        "expected the pinned litellm image (v1.106.5@sha256:<64 hex chars>)"
    )


def test_ci_has_no_litellm_group() -> None:
    """.github/workflows/ci.yml must not sync the removed litellm group."""
    text = (ROOT / ".github/workflows/ci.yml").read_text(encoding="utf-8")
    assert "--group litellm" not in text
