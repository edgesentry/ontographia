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


def _verify_file_sha256(snapshot_dir: Path, fname: str, expected: str | None, source: str) -> None:
    fpath = snapshot_dir / fname
    if not fpath.is_file():
        raise FileNotFoundError(f"missing snapshot file: {fpath}")
    actual = _sha256_file(fpath)
    if expected and actual != expected:
        raise ValueError(
            f"{source} SHA-256 mismatch for {fname}: expected {expected}, got {actual}"
        )


def _verify_large_priora_snapshot(snapshot_dir: Path, manifest: Mapping[str, Any]) -> None:
    metadata_path = snapshot_dir / "fixture_metadata.json"
    if not metadata_path.is_file():
        raise FileNotFoundError(f"missing snapshot fixture metadata: {metadata_path}")
    metadata = json.loads(metadata_path.read_text(encoding="utf-8"))
    if metadata.get("snapshot_id") != manifest.get("snapshot_id"):
        raise ValueError("fixture metadata snapshot_id does not match manifest")
    counts = metadata.get("counts") or {}
    minimums = {"nodes": 10_000, "edges": 5_000, "robots": 20}
    for key, minimum in minimums.items():
        if int(counts.get(key) or 0) < minimum:
            raise ValueError(f"fixture metadata count too low for {key}: {counts.get(key)!r}")
    if (manifest.get("node_counts") or {}) != (counts.get("node_counts") or {}):
        raise ValueError("fixture metadata node counts do not match manifest")
    if (manifest.get("edge_counts") or {}) != (counts.get("edge_counts") or {}):
        raise ValueError("fixture metadata edge counts do not match manifest")
    files = metadata.get("files") or {}
    required = (
        "manifest.json",
        "nodes.parquet",
        "edges.parquet",
        "conflicts.parquet",
        "skipped.parquet",
        "attribution.json",
    )
    for fname in required:
        entry = files.get(fname)
        if not entry:
            raise ValueError(f"fixture metadata missing {fname}")
        expected_sha = entry.get("sha256")
        if not isinstance(expected_sha, str) or len(expected_sha) != 64:
            raise ValueError(f"fixture metadata missing valid SHA-256 for {fname}")
        _verify_file_sha256(snapshot_dir, fname, expected_sha, "fixture metadata")
        expected_bytes = entry.get("bytes")
        if expected_bytes is not None:
            actual_bytes = (snapshot_dir / fname).stat().st_size
            if actual_bytes != int(expected_bytes):
                raise ValueError(
                    f"fixture metadata byte-size mismatch for {fname}: "
                    f"expected {expected_bytes}, got {actual_bytes}"
                )
    tables = manifest.get("tables") or {}
    for fname, table_entry in tables.items():
        expected_rows = (files.get(fname) or {}).get("rows")
        if expected_rows is not None and table_entry.get("rows") != expected_rows:
            raise ValueError(f"fixture metadata row count mismatch for {fname}")


def verify_priora_snapshot(snapshot_dir: Path) -> dict[str, Any]:
    """Verify SHA-256 checksums and metadata of a pinned priora snapshot bundle."""
    manifest_path = snapshot_dir / "manifest.json"
    attr_path = snapshot_dir / "attribution.json"
    if not manifest_path.is_file():
        raise FileNotFoundError(f"missing snapshot manifest: {manifest_path}")
    manifest = json.loads(manifest_path.read_text(encoding="utf-8"))

    if "tables" in manifest:
        _verify_large_priora_snapshot(snapshot_dir, manifest)
        return manifest

    files = manifest.get("files") or {}
    for fname in ("nodes.parquet", "edges.parquet", "conflicts.parquet"):
        entry = files.get(fname)
        if not entry:
            raise ValueError(f"manifest missing {fname}")
        _verify_file_sha256(snapshot_dir, fname, entry.get("sha256"), "manifest")
    if attr_path.is_file():
        attr = json.loads(attr_path.read_text(encoding="utf-8"))
        for fname, info in (attr.get("files") or {}).items():
            _verify_file_sha256(snapshot_dir, fname, info.get("sha256"), "attribution")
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


def _graph_flag(graph: RelateGraphSource) -> str:
    if graph.kind == "priora_snapshot":
        return "--priora-snapshot"
    if graph.kind == "json_graph":
        return "--json-graph"
    raise ValueError(f"unknown graph source kind: {graph.kind!r}")


def _runtime_failure(message: str) -> RelateExecutionResult:
    return RelateExecutionResult(
        ok=False,
        columns=(),
        rows=[],
        error_kind="runtime_error",
        error=message,
    )


def _result_from_payload(data: Mapping[str, Any]) -> RelateExecutionResult:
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


class RelateSession:
    """One embedded Relate graph load serving many NDJSON query requests."""

    def __init__(self, graph: RelateGraphSource, *, runner_path: Path | None = None):
        self.graph = graph
        self.runner_path = runner_path
        self._proc: subprocess.Popen[str] | None = None

    def _start(self) -> subprocess.Popen[str]:
        runner = self.runner_path if self.runner_path is not None else find_relate_runner()
        proc = subprocess.Popen(
            [str(runner), _graph_flag(self.graph), str(self.graph.path), "--stdin-ndjson"],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
            bufsize=1,
        )
        self._proc = proc
        return proc

    def __enter__(self) -> "RelateSession":
        self._start()
        return self

    def __exit__(self, exc_type: Any, exc: Any, tb: Any) -> None:
        self.close()

    def __del__(self) -> None:
        try:
            self.close()
        except Exception:
            pass

    def close(self) -> None:
        proc = self._proc
        if proc is None:
            return
        self._proc = None
        for stream in (proc.stdin, proc.stdout, proc.stderr):
            if stream is not None and not stream.closed:
                try:
                    stream.close()
                except OSError:
                    pass
        try:
            proc.wait(timeout=10)
        except subprocess.TimeoutExpired:
            proc.kill()
            proc.wait(timeout=10)

    def execute(
        self,
        query: str,
        params: Mapping[str, Any] | None = None,
    ) -> RelateExecutionResult:
        proc = self._proc
        if proc is None or proc.poll() is not None:
            self.close()
            proc = self._start()
        if proc.stdin is None or proc.stdout is None:
            raise RuntimeError("RelateSession is not open")
        payload = json.dumps(
            {"query": query, "params": dict(params or {})},
            ensure_ascii=False,
            separators=(",", ":"),
        )
        try:
            proc.stdin.write(payload + "\n")
            proc.stdin.flush()
            line = proc.stdout.readline()
        except (BrokenPipeError, OSError) as exc:
            self.close()
            return _runtime_failure(f"relate-eval-runner session I/O failed: {exc}")
        if not line:
            stderr = ""
            if proc.stderr is not None:
                try:
                    stderr = proc.stderr.read().strip()
                except OSError:
                    stderr = ""
            self.close()
            return _runtime_failure(
                "relate-eval-runner session ended without a result"
                + (f": {stderr}" if stderr else "")
            )
        try:
            data = json.loads(line)
        except json.JSONDecodeError as exc:
            return _runtime_failure(f"invalid JSON from relate-eval-runner session: {exc}")
        return _result_from_payload(data)


def execute_cypher_batch_on_relate(
    graph: RelateGraphSource,
    requests: list[tuple[str, Mapping[str, Any] | None]],
    *,
    runner_path: Path | None = None,
) -> list[RelateExecutionResult]:
    """Execute many queries after one graph load in a single embedded Relate session."""
    with RelateSession(graph, runner_path=runner_path) as session:
        return [session.execute(query, params) for query, params in requests]


def execute_cypher_on_relate(
    graph: RelateGraphSource,
    query: str,
    params: Mapping[str, Any] | None = None,
    *,
    runner_path: Path | None = None,
    session: RelateSession | None = None,
) -> RelateExecutionResult:
    """Execute one parameter-bound read-only Cypher query on embedded Relate.

    Never raises on per-query Cypher syntax, unsupported-feature, write-blocked,
    or runtime/type errors; instead returns a structured RelateExecutionResult.
    """
    if session is not None:
        if session.graph != graph:
            raise ValueError("RelateSession graph does not match the requested graph")
        return session.execute(query, params)

    runner = runner_path if runner_path is not None else find_relate_runner()
    payload = json.dumps(
        {"query": query, "params": dict(params or {})},
        ensure_ascii=False,
    )
    try:
        proc = subprocess.run(
            [str(runner), _graph_flag(graph), str(graph.path), "--stdin-json"],
            input=payload,
            capture_output=True,
            text=True,
            check=False,
        )
    except OSError as exc:
        return _runtime_failure(f"failed to invoke relate-eval-runner: {exc}")

    if proc.returncode != 0:
        err_msg = proc.stderr.strip() or proc.stdout.strip() or f"exit code {proc.returncode}"
        return _runtime_failure(err_msg)

    try:
        data = json.loads(proc.stdout)
    except json.JSONDecodeError as exc:
        return _runtime_failure(f"invalid JSON from relate-eval-runner: {exc}")
    return _result_from_payload(data)
