from __future__ import annotations

import hashlib
import json
import socket
from collections import Counter
from pathlib import Path
from typing import Any

import pytest
import yaml

from examples.llm.eval import run_comparison as rc
from examples.llm.eval import comparison_harness as ch
from examples.llm.eval.relate_executor import RelateSession, verify_priora_snapshot

ROOT = Path(__file__).resolve().parents[3]
SNAPSHOT_DIR = ROOT / "examples" / "llm" / "eval" / "fixtures" / "priora" / "snapshot" / "large-20261218"
ONTOLOGY_PATH = ROOT / "examples" / "llm" / "eval" / "fixtures" / "priora" / "lineage_large.linkml.yaml"
COMPARISON_DIR = ROOT / "examples" / "llm" / "eval" / "fixtures" / "comparison"
QUESTIONS_PATH = COMPARISON_DIR / "lerobot_mujoco_large_questions.json"
GOLDENS_PATH = COMPARISON_DIR / "lerobot_mujoco_large_goldens.json"
GOLD_CHECKS_PATH = COMPARISON_DIR / "lerobot_mujoco_large_gold_checks.json"
SNAPSHOT_FILES = (
    "manifest.json",
    "nodes.parquet",
    "edges.parquet",
    "conflicts.parquet",
    "skipped.parquet",
    "attribution.json",
    "fixture_metadata.json",
)


def load_json(path: Path) -> Any:
    return json.loads(path.read_text(encoding="utf-8"))


def sha256_file(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def clone_snapshot(tmp_path: Path) -> Path:
    dest = tmp_path / "snapshot-copy"
    dest.mkdir()
    for name in SNAPSHOT_FILES:
        (dest / name).symlink_to(SNAPSHOT_DIR / name)
    return dest


def rewrite_json_link(path: Path, doc: Any) -> None:
    path.unlink()
    path.write_text(json.dumps(doc, indent=2, sort_keys=True) + "\n", encoding="utf-8")


def test_large_fixture_checksums_snapshot_id_attribution_and_counts() -> None:
    manifest = verify_priora_snapshot(SNAPSHOT_DIR)
    metadata = load_json(SNAPSHOT_DIR / "fixture_metadata.json")

    assert manifest["snapshot_id"] == "large-20261218"
    assert metadata["snapshot_id"] == "large-20261218"
    assert "Apache-2.0" in metadata["attribution"]
    assert "edgesentry/priora" in metadata["attribution"]
    assert metadata["source_repository"] == "https://github.com/edgesentry/priora"
    attribution = load_json(SNAPSHOT_DIR / "attribution.json")
    assert attribution["format"] == "priora-attribution"
    assert attribution["catalogs"]
    assert len(attribution["sources"]) >= 10_000

    counts = metadata["counts"]
    assert counts["nodes"] == 24_969
    assert counts["edges"] == 24_955
    assert counts["robots"] == 22
    assert counts["nodes"] >= 10_000
    assert counts["edges"] >= 5_000
    assert counts["robots"] >= 20
    assert counts["node_counts"] == manifest["node_counts"]
    assert counts["edge_counts"] == manifest["edge_counts"]

    for name in SNAPSHOT_FILES[:-1]:
        entry = metadata["files"][name]
        path = SNAPSHOT_DIR / name
        assert entry["sha256"] == sha256_file(path)
        assert entry["bytes"] == path.stat().st_size
    for name, table in manifest["tables"].items():
        assert metadata["files"][name]["rows"] == table["rows"]


def test_large_fixture_rejects_tampered_checksum(tmp_path: Path) -> None:
    snapshot = clone_snapshot(tmp_path)
    metadata = load_json(SNAPSHOT_DIR / "fixture_metadata.json")
    metadata["files"]["nodes.parquet"]["sha256"] = "0" * 64
    rewrite_json_link(snapshot / "fixture_metadata.json", metadata)

    with pytest.raises(ValueError, match="SHA-256 mismatch"):
        verify_priora_snapshot(snapshot)


def test_large_fixture_rejects_wrong_snapshot_id(tmp_path: Path) -> None:
    snapshot = clone_snapshot(tmp_path)
    metadata = load_json(SNAPSHOT_DIR / "fixture_metadata.json")
    metadata["snapshot_id"] = "not-large-20261218"
    rewrite_json_link(snapshot / "fixture_metadata.json", metadata)

    with pytest.raises(ValueError, match="snapshot_id"):
        verify_priora_snapshot(snapshot)


def test_large_fixture_rejects_too_low_count(tmp_path: Path) -> None:
    snapshot = clone_snapshot(tmp_path)
    metadata = load_json(SNAPSHOT_DIR / "fixture_metadata.json")
    metadata["counts"]["nodes"] = 9_999
    rewrite_json_link(snapshot / "fixture_metadata.json", metadata)

    with pytest.raises(ValueError, match="count too low"):
        verify_priora_snapshot(snapshot)


def test_large_linkml_ontology_is_pinned_priora_linkml() -> None:
    metadata = load_json(SNAPSHOT_DIR / "fixture_metadata.json")
    assert ONTOLOGY_PATH.name.endswith(".linkml.yaml")
    assert metadata["ontology_file"] == "examples/llm/eval/fixtures/priora/lineage_large.linkml.yaml"
    assert sha256_file(ONTOLOGY_PATH) == metadata["ontology_sha256"]
    assert metadata["source_commit"].startswith("7531e84")

    doc = yaml.safe_load(ONTOLOGY_PATH.read_text(encoding="utf-8"))
    assert isinstance(doc, dict)
    assert doc["linkml_version"] == "1.7.0"
    assert doc["name"] == "priora-lineage"
    assert isinstance(doc.get("classes"), dict) and doc["classes"]
    assert isinstance(doc.get("slots"), dict) and doc["slots"]


def raw_questions() -> list[dict[str, Any]]:
    return list(load_json(QUESTIONS_PATH)["questions"])


def test_large_question_set_mix_coverage_and_determinism_shape() -> None:
    questions = raw_questions()
    assert len(questions) == 32
    assert len({q["id"] for q in questions}) == 32
    counts = Counter(q["category"] for q in questions)
    assert counts == {
        "single_hop": 8,
        "multi_hop": 8,
        "filter": 8,
        "aggregation": 8,
    }

    robot_names = (
        "ALOHA",
        "Franka-FR3",
        "Franka-Panda",
        "Hello-Stretch",
        "Koch-v1.1",
        "LeKiwi",
        "SO-100",
        "SO-101",
        "UFactory-xArm7",
        "UR5e",
        "Unitree-G1",
        "Unitree-Go2",
        "Unitree-H1",
    )
    covered_robots = {
        robot for q in questions for robot in robot_names if robot in json.dumps(q)
    }
    assert len(covered_robots) >= 6

    classes: set[str] = set()

    def collect_classes(value: Any) -> None:
        if isinstance(value, dict):
            for key, item in value.items():
                if key == "class" and isinstance(item, str):
                    classes.add(item)
                else:
                    collect_classes(item)
        elif isinstance(value, list):
            for item in value:
                collect_classes(item)

    for question in questions:
        collect_classes(question["intent"])
    assert {"Robot", "Model", "SimulationAsset", "Dataset", "Task"} <= classes

    checks = {c["id"]: c for c in load_json(GOLD_CHECKS_PATH)["checks"]}
    assert set(checks) == {q["id"] for q in questions}
    for question in questions:
        intent = question["intent"]
        if "limit" in intent:
            assert "order_by" in intent
        check = checks[question["id"]]
        assert check["category"] == question["category"]
        assert check["parquet_query_description"]
        assert check["verified_tables"]
        assert check["gold_rows"]


def test_large_gold_intents_compile_match_goldens_and_execute_to_parquet_rows() -> None:
    bundle = ch.load_lerobot_mujoco_large_bundle()
    assert len(bundle.questions) == 32
    goldens = load_json(GOLDENS_PATH)["cases"]
    checks = {c["id"]: c for c in load_json(GOLD_CHECKS_PATH)["checks"]}
    assert set(goldens) == {q.id for q in bundle.questions}
    assert set(checks) == {q.id for q in bundle.questions}

    with RelateSession(bundle.graph) as session:
        for question in bundle.questions:
            built = bundle.engine.build(question.intent)
            golden = goldens[question.id]
            assert built["query"] == golden["query"]
            assert dict(built.get("params") or {}) == golden["params"]
            result = session.execute(str(built["query"]), dict(built.get("params") or {}))
            assert result.ok, f"{question.id}: {result.error_kind}: {result.error}"
            assert result.rows == checks[question.id]["gold_rows"]
            assert result.rows


def test_existing_question_sets_remain_unchanged_and_are_reported_with_large() -> None:
    small = ch.load_lerobot_mujoco_bundle()
    manufacturing = ch.load_manufacturing_bundle()
    large = ch.load_lerobot_mujoco_large_bundle()

    assert len(small.questions) == 12
    assert len(manufacturing.questions) == 8
    assert len(large.questions) == 32
    assert small.question_set_hash == "sha256:2f1819a3fbbfbf0839c833b541d522cb697ef4a88b811ee57e9cd539ca057aff"
    assert manufacturing.question_set_hash == "sha256:7864c4d028b0b32d65dd8d9a4cda1d9c1f483c0beb3b6ffcc6802c9f3ea84c00"

    result = ch.run_comparison(
        domains=("lerobot_mujoco", "lerobot_mujoco_large", "manufacturing"),
        generated_at="2026-12-18T00:00:00Z",
    )
    domains = {row["domain"] for row in result["summary"]}
    assert domains == {"lerobot_mujoco", "lerobot_mujoco_large", "manufacturing"}
    large_rows = [row for row in result["per_question"] if row["domain"] == "lerobot_mujoco_large"]
    assert len(large_rows) == 32 * 3
    assert {row["outcome"] for row in large_rows} == {"exact_match"}


def test_large_recordings_have_identical_current_schema_hash() -> None:
    bundle = ch.load_lerobot_mujoco_large_bundle()
    for arm in ("intent_first", "direct_text2cypher"):
        path = ch.default_recording_path(ch.RECORDINGS_DIR, "lerobot_mujoco_large", arm, kind="fixture")
        doc = load_json(path)
        assert doc["recording_kind"] == "fixture"
        assert doc["question_set_hash"] == bundle.question_set_hash
        assert doc["schema_text_sha256"] == bundle.schema_text_sha256
        assert len(doc["outputs"]) == 32

    intent_doc = load_json(ch.default_recording_path(ch.RECORDINGS_DIR, "lerobot_mujoco_large", "intent_first", kind="fixture"))
    direct_doc = load_json(ch.default_recording_path(ch.RECORDINGS_DIR, "lerobot_mujoco_large", "direct_text2cypher", kind="fixture"))
    assert intent_doc["schema_text_sha256"] == direct_doc["schema_text_sha256"]


def test_offline_cli_twice_is_deterministic_and_makes_no_network_calls(
    monkeypatch: pytest.MonkeyPatch,
    tmp_path: Path,
) -> None:
    def forbid_network(*args: Any, **kwargs: Any) -> None:
        raise AssertionError("network access is forbidden in offline replay")

    monkeypatch.setattr(ch, "_create_openai_client", forbid_network)
    monkeypatch.setattr(socket, "create_connection", forbid_network)

    out1 = tmp_path / "comparison-1.json"
    out2 = tmp_path / "comparison-2.json"
    assert rc.main(["--json-out", str(out1)]) == 0
    assert rc.main(["--json-out", str(out2)]) == 0

    lines1 = [line for line in out1.read_text(encoding="utf-8").splitlines() if '"generated_at"' not in line]
    lines2 = [line for line in out2.read_text(encoding="utf-8").splitlines() if '"generated_at"' not in line]
    assert lines1 == lines2

    doc1 = load_json(out1)
    doc2 = load_json(out2)
    doc1.pop("generated_at")
    doc2.pop("generated_at")
    assert doc1 == doc2
    assert doc1["mode"] == "offline_replay"
    assert {row["domain"] for row in doc1["summary"]} == {
        "lerobot_mujoco",
        "lerobot_mujoco_large",
        "manufacturing",
    }
    assert len(doc1["per_question"]) == (12 + 32 + 8) * 3

    large_rows = [row for row in doc1["per_question"] if row["domain"] == "lerobot_mujoco_large"]
    assert len(large_rows) == 32 * 3
    assert Counter(row["arm"] for row in large_rows) == {
        "intent_first": 32,
        "direct_text2cypher": 32,
        "intent_first+value_linking": 32,
    }
    assert {row["outcome"] for row in large_rows} == {"exact_match"}


def test_large_schema_exposes_identifiers_types_and_shared_output_contract() -> None:
    bundle = ch.load_lerobot_mujoco_large_bundle()
    classes_section, props_section = bundle.schema_text.split("Properties per class:", 1)
    for cls in bundle.ontology["classes"]:
        cname = cls["name"]
        assert f"- {cname} [identifier: id]" in classes_section, f"missing identifier tag for {cname}"
        assert f"- {cname}: id (identifier): string" in props_section, f"missing typed id for {cname}"

    dataset_line = next(
        line for line in props_section.splitlines() if line.strip().startswith("- Dataset:")
    )
    assert "fps: string" in dataset_line
    assert "fps_typed: float" in dataset_line
    assert "total_episodes: integer" in dataset_line

    for prompt in (ch.DIRECT_CYPHER_SYSTEM_PROMPT, ch.INTENT_FIRST_SYSTEM_PROMPT):
        assert "LIMIT 20" not in prompt
        assert '"limit": 20' not in prompt
        assert "declared scalar identifier property" in prompt
        assert "Return ONLY the columns explicitly requested" in prompt
