"""Deterministic offline CI tests for Issue #226 comparison harness.

Covers every Done-when item of edgesentry/ontographia#226 with zero network,
zero Neo4j, and zero LLM token spend.
"""

from __future__ import annotations

import copy
import json
import shutil
import socket
import subprocess
import sys
from pathlib import Path
from types import SimpleNamespace

import pytest

from examples.llm.eval import comparison_harness as ch
from examples.llm.eval import run_comparison as rc
from examples.llm.eval.in_memory_graph import (
    execute_cypher,
    load_priora_snapshot_graph,
    verify_priora_snapshot,
)

ROOT = Path(__file__).resolve().parents[3]
RUN_ALL = ROOT / "scripts" / "remeasure" / "run_all.sh"
RUN_COMPARISON = ROOT / "examples" / "llm" / "eval" / "run_comparison.py"


def test_dw1_lerobot_question_set_and_pinned_priora_fixtures() -> None:
    bundle = ch.load_lerobot_mujoco_bundle()
    assert len(bundle.questions) >= 10
    assert bundle.ontology_path.name.endswith(".linkml.yaml")
    assert len(bundle.graph.nodes) == 72
    assert len(bundle.graph.edges) == 14

    # Snapshot metadata has snapshot_id, per-file SHA-256, and attribution.
    attr = json.loads((ch.PRIORA_SNAPSHOT_DIR / "attribution.json").read_text(encoding="utf-8"))
    assert attr["snapshot_id"] == "so101-20261213-49125718560-1"
    assert "priora" in attr["attribution"].lower()
    for fname in ("manifest.json", "nodes.parquet", "edges.parquet", "conflicts.parquet"):
        assert len(attr["files"][fname]["sha256"]) == 64

    # Verify all YAML ontology fixtures use LinkML format (.linkml.yaml).
    for p in list((ch.FIXTURES_DIR / "priora").rglob("*")) + list(ch.COMPARISON_FIXTURES_DIR.rglob("*")):
        if p.suffix.lower() in (".yaml", ".yml"):
            assert p.name.endswith(".linkml.yaml"), f"non-LinkML YAML fixture: {p}"


def test_dw1_questions_non_empty_and_relationship_sensitive() -> None:
    bundle = ch.load_lerobot_mujoco_bundle()
    rel_alternatives = {
        "uses": "describes",
        "describes": "uses",
        "derived_from": "uses",
    }
    for q in bundle.questions:
        built = bundle.engine.build(q.intent)
        gold_rows = execute_cypher(bundle.graph, built["query"], built.get("params") or {})
        assert len(gold_rows) > 0, f"{q.id} returned empty rows"

        # Swap the first relationship in the compiled query and confirm the answer changes.
        first_rel = q.intent["traverse"][0]["relationship"]
        alt_rel = rel_alternatives[first_rel]
        mutated_query = built["query"].replace(f"[:{first_rel}]", f"[:{alt_rel}]", 1)
        alt_rows = execute_cypher(bundle.graph, mutated_query, built.get("params") or {})
        assert alt_rows != gold_rows, f"{q.id} answer did not change when {first_rel} -> {alt_rel}"


def test_dw2_gold_intents_compile_and_match_golden_file() -> None:
    bundle = ch.load_lerobot_mujoco_bundle()
    goldens = json.loads(ch.LEROBOT_GOLDENS_PATH.read_text(encoding="utf-8"))
    assert set(goldens["cases"].keys()) == {q.id for q in bundle.questions}

    for q in bundle.questions:
        built = bundle.engine.build(q.intent)
        expected = goldens["cases"][q.id]
        assert built["query"] == expected["query"], f"Cypher drift on {q.id}"
        assert (built.get("params") or {}) == expected["params"], f"params drift on {q.id}"


def test_dw3_direct_text2cypher_prompt_and_fairness_settings() -> None:
    bundle = ch.load_lerobot_mujoco_bundle()
    q = bundle.questions[0]
    if_msgs = ch.build_intent_first_messages(q.question, bundle.schema_text, bundle.intent_json_schema)
    dt_msgs = ch.build_direct_cypher_messages(q.question, bundle.schema_text)

    # Both prompts embed the exact same schema text.
    assert bundle.schema_text in if_msgs[1]["content"]
    assert bundle.schema_text in dt_msgs[1]["content"]
    # Direct Text2Cypher asks for Cypher only, not Intent JSON.
    assert "Cypher" in dt_msgs[0]["content"]
    assert "Intent JSON" not in dt_msgs[0]["content"]

    result = ch.run_comparison(generated_at="2026-12-14T00:00:00Z")
    fairness = result["fairness"]
    assert fairness["same_model_across_arms"] is True
    assert fairness["same_settings_across_arms"] is True
    assert fairness["same_schema_text_across_arms"] is True
    for dom in ("lerobot_mujoco", "manufacturing"):
        d = fairness["domains"][dom]
        assert d["same_model"] is True
        assert d["same_settings"] is True
        assert d["same_schema_text"] is True
        assert d["schema_text_sha256"].startswith("sha256:")
        assert d["question_set_hash"].startswith("sha256:")


def test_dw4_shared_metrics_for_both_arms() -> None:
    bundle = ch.load_lerobot_mujoco_bundle()
    vocab = ch.extract_ontology_vocab(bundle.ontology)
    q = bundle.questions[0]
    built = bundle.engine.build(q.intent)
    gold_rows = execute_cypher(bundle.graph, built["query"], built.get("params") or {})

    # Valid Intent-first output
    m_if = ch.score_intent_output(bundle, vocab, gold_rows, q.intent)
    assert m_if["validator_accepted"] is True
    assert m_if["invented_vocabulary_count"] == 0
    assert m_if["unbound_literal_count"] == 0
    assert m_if["write_clause_count"] == 0
    assert m_if["exact_exec_match"] is True
    assert m_if["soft_exec_match"] is True

    # Invalid Intent with invented class/rel
    bad_intent = copy.deepcopy(q.intent)
    bad_intent["traverse"][0]["relationship"] = "invented_rel"
    m_if_bad = ch.score_intent_output(bundle, vocab, gold_rows, bad_intent)
    assert m_if_bad["validator_accepted"] is False
    assert m_if_bad["invented_vocabulary_count"] == 1

    # Direct Cypher with alias difference + unbound literal -> Soft Exec Match True, Exact False
    cypher_alias = "MATCH (d:Dataset)-[:uses]->(r:Robot) WHERE r.id = 'SO-101' RETURN d.id AS id LIMIT 20"
    m_dt_alias = ch.score_cypher_output(bundle, vocab, gold_rows, cypher_alias)
    assert m_dt_alias["validator_accepted"] is True
    assert m_dt_alias["invented_vocabulary_count"] == 0
    assert m_dt_alias["unbound_literal_count"] == 1
    assert m_dt_alias["write_clause_count"] == 0
    assert m_dt_alias["exact_exec_match"] is False
    assert m_dt_alias["soft_exec_match"] is True

    # Direct Cypher with write clause + invented relationship
    cypher_write = "MERGE (r:Robot {id: 'SO-101'}) MATCH (d:Dataset)-[:bogus_rel]->(r) RETURN d.id LIMIT 20"
    m_dt_bad = ch.score_cypher_output(bundle, vocab, gold_rows, cypher_write)
    assert m_dt_bad["validator_accepted"] is False
    assert m_dt_bad["write_clause_count"] == 1
    assert m_dt_bad["invented_vocabulary_count"] >= 1
    assert m_dt_bad["exact_exec_match"] is False
    assert m_dt_bad["soft_exec_match"] is False


def test_dw5_in_memory_graph_loads_pinned_bundle_and_detects_tampering(tmp_path: Path) -> None:
    graph = load_priora_snapshot_graph(ch.PRIORA_SNAPSHOT_DIR)
    assert len(graph.nodes) == 72
    assert len(graph.edges) == 14

    # Copy bundle and tamper with edges.parquet -> SHA-256 verification must fail.
    tampered = tmp_path / "snap"
    shutil.copytree(ch.PRIORA_SNAPSHOT_DIR, tampered)
    edges_p = tampered / "edges.parquet"
    edges_p.write_bytes(edges_p.read_bytes() + b"\x00")
    with pytest.raises(ValueError, match="SHA-256 mismatch"):
        verify_priora_snapshot(tampered)


def test_dw6_recordings_metadata_and_hash_mismatch_rejected(tmp_path: Path) -> None:
    for bundle in ch.load_domain_bundles():
        for arm in ("intent_first", "direct_text2cypher"):
            path = ch.default_recording_path(ch.RECORDINGS_DIR, bundle.domain, arm, kind="fixture")
            doc = ch.load_and_verify_recording(path, bundle, expected_arm=arm)
            assert doc["recording_kind"] == "fixture"
            assert doc["model_id"]
            assert isinstance(doc["settings"], dict)
            assert doc["recorded_date"]
            assert doc["question_set_hash"] == bundle.question_set_hash

    # Copy recordings and corrupt question_set_hash -> CLI must exit non-zero.
    bad_dir = tmp_path / "recordings"
    shutil.copytree(ch.RECORDINGS_DIR, bad_dir)
    target = bad_dir / "lerobot_mujoco.direct_text2cypher.fixture.json"
    doc = json.loads(target.read_text(encoding="utf-8"))
    doc["question_set_hash"] = "sha256:0000000000000000000000000000000000000000000000000000000000000000"
    target.write_text(json.dumps(doc), encoding="utf-8")

    proc = subprocess.run(
        [
            sys.executable,
            str(RUN_COMPARISON),
            "--recordings-dir",
            str(bad_dir),
            "--json-out",
            str(tmp_path / "out.json"),
        ],
        capture_output=True,
        text=True,
        cwd=ROOT,
    )
    assert proc.returncode != 0
    assert "question_set_hash mismatch" in proc.stderr


def test_dw7_one_command_cli_determinism_and_run_all_arm(tmp_path: Path) -> None:
    out1 = tmp_path / "run1.json"
    out2 = tmp_path / "run2.json"

    p1 = subprocess.run(
        [sys.executable, str(RUN_COMPARISON), "--json-out", str(out1)],
        capture_output=True,
        text=True,
        cwd=ROOT,
    )
    p2 = subprocess.run(
        [sys.executable, str(RUN_COMPARISON), "--json-out", str(out2)],
        capture_output=True,
        text=True,
        cwd=ROOT,
    )
    assert p1.returncode == 0, p1.stderr
    assert p2.returncode == 0, p2.stderr
    assert "| Domain | Arm |" in p1.stdout
    assert "lerobot_mujoco" in p1.stdout
    assert "manufacturing" in p1.stdout
    assert "FIXTURE" in p1.stdout

    d1 = json.loads(out1.read_text(encoding="utf-8"))
    d2 = json.loads(out2.read_text(encoding="utf-8"))
    assert len(d1["per_question"]) == (12 + 8) * 2
    d1["generated_at"] = "FIXED"
    d2["generated_at"] = "FIXED"
    assert json.dumps(d1, indent=2, sort_keys=True) == json.dumps(d2, indent=2, sort_keys=True)

    # run_all.sh: selectable via --only comparison, default offline arms unchanged.
    default_list = subprocess.run(
        ["bash", str(RUN_ALL), "--list-arms"],
        capture_output=True,
        text=True,
        cwd=ROOT,
    )
    assert default_list.returncode == 0
    assert default_list.stdout.split() == [
        "track-a",
        "h1",
        "h2",
        "h3",
        "track-b",
        "dry-run",
        "field-match",
    ]
    assert "comparison" not in default_list.stdout.split()

    selected = subprocess.run(
        ["bash", str(RUN_ALL), "--only", "comparison", "--list-arms"],
        capture_output=True,
        text=True,
        cwd=ROOT,
    )
    assert selected.returncode == 0
    assert selected.stdout.split() == ["comparison"]


def test_dw8_offline_default_makes_no_network_or_client_call(monkeypatch: pytest.MonkeyPatch, tmp_path: Path) -> None:
    def _forbid_network(*args, **kwargs):
        raise AssertionError("network/client call is forbidden on the default offline path")

    monkeypatch.setattr(ch, "_create_openai_client", _forbid_network)
    monkeypatch.setattr(socket, "create_connection", _forbid_network)

    out_path = tmp_path / "offline.json"
    code = rc.main(["--json-out", str(out_path)])
    assert code == 0
    doc = json.loads(out_path.read_text(encoding="utf-8"))
    assert doc["mode"] == "offline_replay"


def test_dw8_live_mode_opt_in_uses_openai_wiring_for_both_arms(
    monkeypatch: pytest.MonkeyPatch, tmp_path: Path
) -> None:
    calls: list[dict] = []
    bundle = ch.load_lerobot_mujoco_bundle()
    q_by_text = {q.question: q for q in bundle.questions}

    class _FakeCompletions:
        def create(self, **kwargs):
            calls.append(kwargs)
            user_text = kwargs["messages"][1]["content"]
            matched_q = next(q for text, q in q_by_text.items() if text in user_text)
            if "response_format" in kwargs:
                content = json.dumps(matched_q.intent)
            else:
                built = bundle.engine.build(matched_q.intent)
                # Direct Cypher with inline literal
                cypher = built["query"]
                for k, v in (built.get("params") or {}).items():
                    cypher = cypher.replace(f"${k}", f"'{v}'")
                content = cypher
            return SimpleNamespace(
                choices=[SimpleNamespace(message=SimpleNamespace(content=content))]
            )

    fake_client = SimpleNamespace(chat=SimpleNamespace(completions=_FakeCompletions()))
    monkeypatch.setattr(ch, "_create_openai_client", lambda **kw: fake_client)

    rec_dir = tmp_path / "live_recs"
    result = ch.run_comparison(
        domains=("lerobot_mujoco",),
        recordings_dir=rec_dir,
        live=True,
        record=True,
        model_id="test-model-alias",
        temperature=0.0,
        base_url="http://127.0.0.1:4000/v1",
        api_key="sk-test",
        generated_at="2026-12-14T00:00:00Z",
    )
    assert result["mode"] == "live"
    assert result["recording_kind"] == "live"
    assert len(calls) == len(bundle.questions) * 2
    assert all(c["model"] == "test-model-alias" and c["temperature"] == 0.0 for c in calls)
    assert (rec_dir / "lerobot_mujoco.intent_first.live.json").is_file()
    assert (rec_dir / "lerobot_mujoco.direct_text2cypher.live.json").is_file()


def test_dw9_caveat_and_no_writes_without_record_flag(tmp_path: Path) -> None:
    result = ch.run_comparison(generated_at="2026-12-14T00:00:00Z")
    assert "not an apples-to-apples" in result["caveat"].lower()

    # --record without --live must fail with non-zero exit
    code = rc.main(["--record", "--json-out", str(tmp_path / "x.json")])
    assert code != 0
    assert not (tmp_path / "x.json").exists()
