"""Offline Cypher execution wrapper backed by the embedded Relate Rust runner.

Executes parameter-bound Cypher / Cypher 25 queries against an in-memory
Relate database (`relate = "=1.5.0"`, external OSS by Neo4j, Apache-2.0) via
the workspace dev/eval binary `relate-eval-runner` in
`crates/ontographia-integration-tests`.

Runs 100% offline: no network, no API key, and no Neo4j or other server.
"""

from __future__ import annotations

import hashlib
import json
import os
import re
import subprocess
from dataclasses import dataclass
from pathlib import Path
from typing import Any, Mapping

ROOT = Path(__file__).resolve().parents[3]

WRITE_CLAUSE_RE = re.compile(
    r"\b(?:CREATE|MERGE|DELETE|DETACH\s+DELETE|SET|REMOVE|DROP|LOAD\s+CSV|FOREACH|CALL\s*\{)\b",
    re.IGNORECASE,
)


@dataclass(frozen=True)
class RelateGraphSource:
    """Reference to an offline graph fixture loaded into embedded Relate."""

    kind: str  # "priora_snapshot" | "json_graph"
    path: Path


@dataclass(frozen=True)
class RelateExecutionResult:
    """Structured outcome of executing one Cypher query on embedded Relate."""

    ok: bool
    columns: tuple[str, ...]
    rows: list[dict[str, Any]]
    error_kind: str | None = None
    error: str | None = None
    neo4j_code: str | None = None
    error_class: str | None = None


def _sha256_file(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def verify_priora_snapshot(snapshot_dir: Path) -> dict[str, Any]:
    """Verify SHA-256 checksums and metadata of a pinned priora snapshot bundle."""
    manifest_path = snapshot_dir / "manifest.json"
    attr_path = snapshot_dir / "attribution.json"
    if not manifest_path.is_file():
        raise FileNotFoundError(f"missing snapshot manifest: {manifest_path}")
    manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
    files = manifest.get("files") or {}
    for fname in ("nodes.parquet", "edges.parquet", "conflicts.parquet"):
        entry = files.get(fname)
        if not entry:
            raise ValueError(f"manifest missing {fname}")
        fpath = snapshot_dir / fname
        if not fpath.is_file():
            raise FileNotFoundError(f"missing snapshot file: {fpath}")
        actual = _sha256_file(fpath)
        expected = entry.get("sha256")
        if expected and actual != expected:
            raise ValueError(
                f"SHA-256 mismatch for {fname}: expected {expected}, got {actual}"
            )
    if attr_path.is_file():
        attr = json.loads(attr_path.read_text(encoding="utf-8"))
        for fname, info in (attr.get("files") or {}).items():
            fpath = snapshot_dir / fname
            actual = _sha256_file(fpath)
            expected = info.get("sha256")
            if expected and actual != expected:
                raise ValueError(
                    f"attribution SHA-256 mismatch for {fname}: expected {expected}, got {actual}"
                )
    return manifest


def strip_cypher_strings_and_comments(query: str) -> str:
    """Replace string literals and comments with spaces for safe structural scanning."""
    out: list[str] = []
    i = 0
    n = len(query)
    while i < n:
        ch = query[i]
        if ch == "/" and i + 1 < n and query[i + 1] == "/":
            while i < n and query[i] != "\n":
                i += 1
            out.append(" ")
        elif ch == "/" and i + 1 < n and query[i + 1] == "*":
            i += 2
            while i + 1 < n and not (query[i] == "*" and query[i + 1] == "/"):
                i += 1
            i += 2
            out.append(" ")
        elif ch in ("'", '"'):
            quote = ch
            i += 1
            while i < n:
                if query[i] == "\\" and i + 1 < n:
                    i += 2
                    continue
                if query[i] == quote:
                    i += 1
                    break
                i += 1
            out.append(" '' ")
        else:
            out.append(ch)
            i += 1
    return "".join(out)


def count_write_clauses(query: str) -> int:
    """Count mutating/write clauses outside string literals and comments."""
    cleaned = strip_cypher_strings_and_comments(query)
    return len(WRITE_CLAUSE_RE.findall(cleaned))


def find_relate_runner() -> Path:
    """Locate the pre-built relate-eval-runner binary (or build it offline once)."""
    env_override = os.environ.get("ONTOGRAPHIA_RELATE_RUNNER")
    if env_override:
        p = Path(env_override)
        if p.is_file():
            return p
        raise FileNotFoundError(
            f"ONTOGRAPHIA_RELATE_RUNNER points to missing binary: {p}"
        )

    exe_suffix = ".exe" if os.name == "nt" else ""
    bin_name = f"relate-eval-runner{exe_suffix}"
    for profile in ("release", "debug"):
        candidate = ROOT / "target" / profile / bin_name
        if candidate.is_file():
            return candidate

    proc = subprocess.run(
        [
            "cargo",
            "build",
            "--offline",
            "-p",
            "ontographia-integration-tests",
            "--bin",
            "relate-eval-runner",
        ],
        cwd=ROOT,
        capture_output=True,
        text=True,
    )
    debug_bin = ROOT / "target" / "debug" / bin_name
    if proc.returncode == 0 and debug_bin.is_file():
        return debug_bin

    raise FileNotFoundError(
        "relate-eval-runner binary not found and offline cargo build failed. "
        "Build it with: cargo build -p ontographia-integration-tests --bin relate-eval-runner\n"
        f"stderr: {proc.stderr.strip()}"
    )


def execute_cypher_on_relate(
    graph: RelateGraphSource,
    query: str,
    params: Mapping[str, Any] | None = None,
    *,
    runner_path: Path | None = None,
) -> RelateExecutionResult:
    """Execute one parameter-bound read-only Cypher query on embedded Relate.

    Never raises on per-query Cypher syntax, unsupported-feature, write-blocked,
    or runtime/type errors; instead returns a structured RelateExecutionResult.
    """
    runner = runner_path if runner_path is not None else find_relate_runner()
    if graph.kind == "priora_snapshot":
        flag = "--priora-snapshot"
    elif graph.kind == "json_graph":
        flag = "--json-graph"
    else:
        raise ValueError(f"unknown graph source kind: {graph.kind!r}")

    payload = json.dumps(
        {"query": query, "params": dict(params or {})},
        ensure_ascii=False,
    )
    try:
        proc = subprocess.run(
            [str(runner), flag, str(graph.path), "--stdin-json"],
            input=payload,
            capture_output=True,
            text=True,
            check=False,
        )
    except OSError as exc:
        return RelateExecutionResult(
            ok=False,
            columns=(),
            rows=[],
            error_kind="runtime_error",
            error=f"failed to invoke relate-eval-runner: {exc}",
        )

    if proc.returncode != 0:
        err_msg = proc.stderr.strip() or proc.stdout.strip() or f"exit code {proc.returncode}"
        return RelateExecutionResult(
            ok=False,
            columns=(),
            rows=[],
            error_kind="runtime_error",
            error=err_msg,
        )

    try:
        data = json.loads(proc.stdout)
    except json.JSONDecodeError as exc:
        return RelateExecutionResult(
            ok=False,
            columns=(),
            rows=[],
            error_kind="runtime_error",
            error=f"invalid JSON from relate-eval-runner: {exc}",
        )

    if data.get("ok"):
        return RelateExecutionResult(
            ok=True,
            columns=tuple(str(c) for c in (data.get("columns") or [])),
            rows=list(data.get("rows") or []),
        )

    return RelateExecutionResult(
        ok=False,
        columns=(),
        rows=[],
        error_kind=str(data.get("error_kind") or "runtime_error"),
        error=str(data.get("error") or "unknown Relate error"),
        neo4j_code=data.get("neo4j_code"),
        error_class=data.get("error_class"),
    )
