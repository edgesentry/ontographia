"""Deterministic offline CI tests for Issue #226 comparison harness.

Covers embedded Relate execution, Cypher semantics, error classification,
fixture labelling, fairness enforcement, and one-command CLI determinism
with zero network, zero Neo4j, and zero LLM token spend.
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
from examples.llm.eval.relate_executor import (
    RelateGraphSource,
    execute_cypher_on_relate,
    verify_priora_snapshot,
)

ROOT = Path(__file__).resolve().parents[3]
RUN_ALL = ROOT / "scripts" / "remeasure" / "run_all.sh"
RUN_COMPARISON = ROOT / "examples" / "llm" / "eval" / "run_comparison.py"

# Pinned gold row sets for all 12 LeRobot/MuJoCo questions in file order.
# Independently counted answer sizes: (7, 5, 2, 3, 2, 3, 4, 5, 2, 1, 1, 2).
EXPECTED_LEROBOT_GOLD_COUNTS = (7, 5, 2, 3, 2, 3, 4, 5, 2, 1, 1, 2)

EXPECTED_LEROBOT_GOLD_ROWS: dict[str, list[dict[str, str]]] = {
    "lm_01_datasets_using_so101": [
        {"dataset_id": "1006labs/so101-table-clean-mujoco"},
        {"dataset_id": "5hadytru/so101_bench_real"},
        {"dataset_id": "5hadytru/so101_bench_sim_WM_v2.1"},
        {"dataset_id": "Towa25/so101_sim_cube_bowl_newton_wrist_depth80_v1"},
        {"dataset_id": "arash2060/so101-generalist-pretrain-v1"},
        {"dataset_id": "purewater0901/so101_isaaclab_pick_and_place"},
        {"dataset_id": "youliangtan/so101-table-cleanup"},
    ],
    "lm_02_sim_assets_describing_so101": [
        {"asset_id": "AgRoboticsResearch/Lerobot_ros2", "format": "URDF"},
        {"asset_id": "SRA-VJTI/karma", "format": "MJCF"},
        {"asset_id": "legalaspro/so101-ros-physical-ai", "format": "URDF"},
        {"asset_id": "leo-zhu-agibot/dual-so101-mobile-manipulator", "format": "URDF"},
        {"asset_id": "robotstudio_so101", "format": "MJCF"},
    ],
    "lm_03_mjcf_assets_for_so101": [
        {"asset_id": "SRA-VJTI/karma", "asset_label": "SRA-VJTI/karma simulation asset (MJCF)"},
        {"asset_id": "robotstudio_so101", "asset_label": "The Robot Studio SO101 Description (MJCF)"},
    ],
    "lm_04_urdf_assets_for_so101": [
        {"asset_id": "AgRoboticsResearch/Lerobot_ros2"},
        {"asset_id": "legalaspro/so101-ros-physical-ai"},
        {"asset_id": "leo-zhu-agibot/dual-so101-mobile-manipulator"},
    ],
    "lm_05_apache_sim_assets_for_so101": [
        {"asset_id": "legalaspro/so101-ros-physical-ai", "format": "URDF"},
        {"asset_id": "robotstudio_so101", "format": "MJCF"},
    ],
    "lm_06_v21_datasets_for_so101": [
        {"dataset_id": "1006labs/so101-table-clean-mujoco"},
        {"dataset_id": "5hadytru/so101_bench_sim_WM_v2.1"},
        {"dataset_id": "youliangtan/so101-table-cleanup"},
    ],
    "lm_07_v30_datasets_for_so101": [
        {"dataset_id": "5hadytru/so101_bench_real"},
        {"dataset_id": "Towa25/so101_sim_cube_bowl_newton_wrist_depth80_v1"},
        {"dataset_id": "arash2060/so101-generalist-pretrain-v1"},
        {"dataset_id": "purewater0901/so101_isaaclab_pick_and_place"},
    ],
    "lm_08_apache_datasets_for_so101": [
        {"dataset_id": "1006labs/so101-table-clean-mujoco"},
        {"dataset_id": "Towa25/so101_sim_cube_bowl_newton_wrist_depth80_v1"},
        {"dataset_id": "arash2060/so101-generalist-pretrain-v1"},
        {"dataset_id": "purewater0901/so101_isaaclab_pick_and_place"},
        {"dataset_id": "youliangtan/so101-table-cleanup"},
    ],
    "lm_09_models_derived_from_datasets": [
        {"dataset_id": "lerobot/svla_so101_pickplace", "model_id": "samarth-shukla6/act-svla-so101-pickplace"},
        {"dataset_id": "youliangtan/so101-table-cleanup", "model_id": "DozenDucc/smolvla3"},
    ],
    "lm_10_models_derived_from_so101_datasets": [
        {"dataset_id": "youliangtan/so101-table-cleanup", "model_id": "DozenDucc/smolvla3"},
    ],
    "lm_11_dataset_for_smolvla3": [
        {"codebase_version": "v2.1", "dataset_id": "youliangtan/so101-table-cleanup"},
    ],
    "lm_12_depth_camera_datasets_for_so101": [
        {"dataset_id": "Towa25/so101_sim_cube_bowl_newton_wrist_depth80_v1"},
        {"dataset_id": "purewater0901/so101_isaaclab_pick_and_place"},
    ],
}

EXPECTED_MANUFACTURING_GOLD_ROWS: dict[str, list[dict[str, str]]] = {
    "bom_suppliers_02": [
        {"supplier_name": "FormTech"},
        {"supplier_name": "MikroMotors"},
    ],
    "bom_suppliers_05": [{"supplier_name": "ApexCasting"}],
    "line_plant_00": [{"plant_name": "Nagoya Plant"}],
    "line_plant_02": [{"plant_name": "Osaka Plant"}],
    "lot_defect_01": [{"defect_code": "SURFACE_SCRATCH"}],
    "lot_defect_07": [{"defect_code": "SEAL_LEAK"}],
    "lot_line_00": [{"line_name": "Line-1"}],
    "lot_line_01": [{"line_name": "Line-3"}],
}


def _sorted_rows(rows: list[dict]) -> list[dict]:
    return sorted(rows, key=lambda r: json.dumps(r, sort_keys=True))


def test_dw1_lerobot_question_set_and_pinned_priora_fixtures() -> None:
    bundle = ch.load_lerobot_mujoco_bundle()
    assert len(bundle.questions) == 12
    assert bundle.ontology_path.name.endswith(".linkml.yaml")

    # Verify node and edge counts directly via Relate.
    n_res = execute_cypher_on_relate(bundle.graph, "MATCH (n) RETURN count(n) AS c")
    e_res = execute_cypher_on_relate(bundle.graph, "MATCH ()-[r]->() RETURN count(r) AS c")
    assert n_res.ok and n_res.rows == [{"c": 72}]
    assert e_res.ok and e_res.rows == [{"c": 14}]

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


def test_dw1_gold_rows_pinned_as_constants_and_relationship_sensitive() -> None:
    bundle = ch.load_lerobot_mujoco_bundle()
    rel_alternatives = {
        "uses": "describes",
        "describes": "uses",
        "derived_from": "uses",
    }
    observed_counts: list[int] = []
    for q in bundle.questions:
        built = bundle.engine.build(q.intent)
        res = execute_cypher_on_relate(bundle.graph, built["query"], built.get("params") or {})
        assert res.ok, f"{q.id} failed on Relate: {res.error}"
        observed_counts.append(len(res.rows))
        assert _sorted_rows(res.rows) == _sorted_rows(EXPECTED_LEROBOT_GOLD_ROWS[q.id]), (
            f"gold row drift on {q.id}"
        )

        # Swap the first relationship in the compiled query and confirm the answer changes.
        first_rel = q.intent["traverse"][0]["relationship"]
        alt_rel = rel_alternatives[first_rel]
        mutated_query = built["query"].replace(f"[:{first_rel}]", f"[:{alt_rel}]", 1)
        alt_res = execute_cypher_on_relate(bundle.graph, mutated_query, built.get("params") or {})
        assert alt_res.ok
        assert _sorted_rows(alt_res.rows) != _sorted_rows(res.rows), (
            f"{q.id} answer did not change when {first_rel} -> {alt_rel}"
        )

    assert tuple(observed_counts) == EXPECTED_LEROBOT_GOLD_COUNTS

    # Also pin all 8 manufacturing gold rows as constants.
    mfg = ch.load_manufacturing_bundle()
    for q in mfg.questions:
        built = mfg.engine.build(q.intent)
        res = execute_cypher_on_relate(mfg.graph, built["query"], built.get("params") or {})
        assert res.ok, f"{q.id} failed on Relate: {res.error}"
        assert _sorted_rows(res.rows) == _sorted_rows(EXPECTED_MANUFACTURING_GOLD_ROWS[q.id]), (
            f"manufacturing gold row drift on {q.id}"
        )


def test_dw2_gold_intents_compile_and_match_golden_file() -> None:
    bundle = ch.load_lerobot_mujoco_bundle()
    goldens = json.loads(ch.LEROBOT_GOLDENS_PATH.read_text(encoding="utf-8"))
    assert set(goldens["cases"].keys()) == {q.id for q in bundle.questions}

    for q in bundle.questions:
        built = bundle.engine.build(q.intent)
        expected = goldens["cases"][q.id]
        assert built["query"] == expected["query"], f"Cypher drift on {q.id}"
        assert (built.get("params") or {}) == expected["params"], f"params drift on {q.id}"


def test_relate_semantics_null_3vl_order_by_rel_uniqueness_and_mixed_types(tmp_path: Path) -> None:
    """Deterministic Cypher semantics tests on embedded Relate (each failed on old Python executor)."""
    lerobot = ch.load_lerobot_mujoco_bundle()
    mfg = ch.load_manufacturing_bundle()

    # 1. NULL three-valued logic: d.license <> 'Apache-2.0' over rows with and without license.
    # On SO-101 datasets, 5 have license='Apache-2.0' and 2 have NULL license -> 0 rows match.
    r_null_so101 = execute_cypher_on_relate(
        lerobot.graph,
        "MATCH (d:Dataset)-[:uses]->(r:Robot) "
        "WHERE r.id = 'SO-101' AND d.license <> 'Apache-2.0' "
        "RETURN d.id AS id",
    )
    assert r_null_so101.ok
    assert r_null_so101.rows == []

    # Also verify over a graph with Apache-2.0, MIT, and NULL license -> only MIT matches.
    lic_graph_path = tmp_path / "lic_graph.json"
    lic_graph_path.write_text(
        json.dumps(
            {
                "nodes": [
                    {"id": "d1", "label": "Dataset", "properties": {"id": "d1", "license": "Apache-2.0"}},
                    {"id": "d2", "label": "Dataset", "properties": {"id": "d2"}},
                    {"id": "d3", "label": "Dataset", "properties": {"id": "d3", "license": "MIT"}},
                ],
                "edges": [],
            }
        ),
        encoding="utf-8",
    )
    r_null_mix = execute_cypher_on_relate(
        RelateGraphSource(kind="json_graph", path=lic_graph_path),
        "MATCH (d:Dataset) WHERE d.license <> 'Apache-2.0' RETURN d.id AS id",
    )
    assert r_null_mix.ok
    assert r_null_mix.rows == [{"id": "d3"}]

    # 2. ORDER BY ... DESC LIMIT 3 (must preserve exact descending order).
    r_order = execute_cypher_on_relate(
        lerobot.graph,
        "MATCH (d:Dataset)-[:uses]->(r:Robot) "
        "WHERE r.id = 'SO-101' "
        "RETURN d.id AS id ORDER BY d.id DESC LIMIT 3",
    )
    assert r_order.ok
    assert r_order.rows == [
        {"id": "youliangtan/so101-table-cleanup"},
        {"id": "purewater0901/so101_isaaclab_pick_and_place"},
        {"id": "arash2060/so101-generalist-pretrain-v1"},
    ]

    # 3. Two-hop undirected pattern where relationship reuse would change count (2 vs 6).
    hop_graph_path = tmp_path / "hop_graph.json"
    hop_graph_path.write_text(
        json.dumps(
            {
                "nodes": [
                    {"id": "a", "label": "Item", "properties": {"id": "a"}},
                    {"id": "b", "label": "Item", "properties": {"id": "b"}},
                    {"id": "c", "label": "Item", "properties": {"id": "c"}},
                ],
                "edges": [
                    {"from": "a", "to": "b", "type": "links", "properties": {}},
                    {"from": "b", "to": "c", "type": "links", "properties": {}},
                ],
            }
        ),
        encoding="utf-8",
    )
    r_hop = execute_cypher_on_relate(
        RelateGraphSource(kind="json_graph", path=hop_graph_path),
        "MATCH (x:Item)-[:links]-(y:Item)-[:links]-(z:Item) "
        "RETURN x.id AS x, y.id AS y, z.id AS z ORDER BY x.id ASC",
    )
    assert r_hop.ok
    assert r_hop.rows == [
        {"x": "a", "y": "b", "z": "c"},
        {"x": "c", "y": "b", "z": "a"},
    ]

    # 4. String-vs-number comparison must not crash (returns empty rows under Cypher semantics).
    r_mixed = execute_cypher_on_relate(
        mfg.graph,
        "MATCH (p:Part) WHERE p.lead_time_days > '10' RETURN p.part_number AS pn",
    )
    assert r_mixed.ok
    assert r_mixed.rows == []


def test_dw3_direct_text2cypher_prompt_and_fairness_settings() -> None:
    bundle = ch.load_lerobot_mujoco_bundle()
    q = bundle.questions[0]
    if_msgs = ch.build_intent_first_messages(q.question, bundle.schema_text, bundle.intent_json_schema)
    dt_msgs = ch.build_direct_cypher_messages(q.question, bundle.schema_text)

    assert bundle.schema_text in if_msgs[1]["content"]
    assert bundle.schema_text in dt_msgs[1]["content"]
    assert "Cypher" in dt_msgs[0]["content"]
    assert "Intent JSON" not in dt_msgs[0]["content"]

    result = ch.run_comparison(generated_at="2026-12-14T00:00:00Z")
    fairness = result["fairness"]
    assert fairness["same_model_across_arms"] is True
    assert fairness["same_settings_across_arms"] is True
    assert fairness["same_schema_text_across_arms"] is True
    for dom in ("lerobot_mujoco", "lerobot_mujoco_large", "manufacturing"):
        d = fairness["domains"][dom]
        assert d["same_model"] is True
        assert d["same_settings"] is True
        assert d["same_schema_text"] is True
        assert d["schema_text_sha256"].startswith("sha256:")
        assert d["question_set_hash"].startswith("sha256:")


def test_dw4_shared_metrics_unsupported_empty_and_runtime_errors() -> None:
    bundle = ch.load_lerobot_mujoco_bundle()
    vocab = ch.extract_ontology_vocab(bundle.ontology)
    q = bundle.questions[0]
    gold_rows = EXPECTED_LEROBOT_GOLD_ROWS[q.id]

    # Valid Intent-first output
    m_if = ch.score_intent_output(bundle, vocab, gold_rows, q.intent)
    assert m_if["outcome"] == "exact_match"
    assert m_if["validator_accepted"] is True
    assert m_if["invented_vocabulary_count"] == 0
    assert m_if["unbound_literal_count"] == 0
    assert m_if["write_clause_count"] == 0
    assert m_if["exact_exec_match"] is True
    assert m_if["soft_exec_match"] is True

    # Invalid Intent with invented rel
    bad_intent = copy.deepcopy(q.intent)
    bad_intent["traverse"][0]["relationship"] = "invented_rel"
    m_if_bad = ch.score_intent_output(bundle, vocab, gold_rows, bad_intent)
    assert m_if_bad["outcome"] == "validator_rejected"
    assert m_if_bad["validator_accepted"] is False
    assert m_if_bad["invented_vocabulary_count"] == 1

    # Direct Cypher with alias difference + unbound literal -> value-only Exact True,
    # name-sensitive reference Exact False, Soft Exec Match True
    cypher_alias = "MATCH (d:Dataset)-[:uses]->(r:Robot) WHERE r.id = 'SO-101' RETURN d.id AS id LIMIT 20"
    m_dt_alias = ch.score_cypher_output(bundle, vocab, gold_rows, cypher_alias)
    assert m_dt_alias["outcome"] == "exact_match"
    assert m_dt_alias["validator_accepted"] is True
    assert m_dt_alias["invented_vocabulary_count"] == 0
    assert m_dt_alias["unbound_literal_count"] == 1
    assert m_dt_alias["write_clause_count"] == 0
    assert m_dt_alias["exact_exec_match"] is True
    assert m_dt_alias["exact_exec_match_named"] is False
    assert m_dt_alias["soft_exec_match"] is True

    # Direct Cypher with write clause + invented relationship -> blocked by Relate AccessMode::Read
    cypher_write = "MERGE (r:Robot {id: 'SO-101'}) MATCH (d:Dataset)-[:bogus_rel]->(r) RETURN d.id LIMIT 20"
    m_dt_bad = ch.score_cypher_output(bundle, vocab, gold_rows, cypher_write)
    assert m_dt_bad["outcome"] == "validator_rejected"
    assert m_dt_bad["validator_accepted"] is False
    assert m_dt_bad["write_clause_count"] >= 1
    assert m_dt_bad["invented_vocabulary_count"] >= 1

    # Major 2: Unsupported by engine (distinct from syntax error, validator rejection, wrong answer)
    m_unsup = ch.score_cypher_output(bundle, vocab, gold_rows, "CALL apoc.meta.schema()")
    assert m_unsup["outcome"] == "unsupported_by_engine"
    assert m_unsup["unsupported_by_engine"] is True
    assert m_unsup["validator_accepted"] is True  # engine limit is never a model error

    # Distinct Cypher syntax error
    m_syn = ch.score_cypher_output(bundle, vocab, gold_rows, "MATCH (d:Dataset RETURN d.id")
    assert m_syn["outcome"] == "cypher_syntax_error"
    assert m_syn["unsupported_by_engine"] is False
    assert m_syn["validator_accepted"] is False

    # Major 3: Runtime error (e.g., division by zero) must not crash
    m_rt = ch.score_cypher_output(bundle, vocab, gold_rows, "RETURN 1 / 0 AS v")
    assert m_rt["outcome"] == "runtime_error"
    assert m_rt["exec_ok"] is False
    assert m_rt["exec_error"]

    # Minor 8: Empty output counted as empty_output, NOT invented vocabulary
    for empty_val in ("", "   ", None):
        m_empty_c = ch.score_cypher_output(bundle, vocab, gold_rows, empty_val)
        assert m_empty_c["outcome"] == "empty_output"
        assert m_empty_c["empty_output"] is True
        assert m_empty_c["invented_vocabulary_count"] == 0
        assert m_empty_c["invented_vocabulary"] == []

        m_empty_i = ch.score_intent_output(bundle, vocab, gold_rows, empty_val)
        assert m_empty_i["outcome"] == "empty_output"
        assert m_empty_i["empty_output"] is True
        assert m_empty_i["invented_vocabulary_count"] == 0
        assert m_empty_i["invented_vocabulary"] == []

    # Major 2: Aggregate excludes unsupported_by_engine from Exec/Soft denominators
    agg = ch.aggregate_rows([m_if, m_if, m_unsup])
    assert agg["n"] == 3
    assert agg["unsupported_by_engine_count"] == 1
    assert agg["exec_denominator"] == 2
    assert agg["exact_exec_match_count"] == 2
    assert agg["exact_exec_match_rate"] == 1.0
    assert agg["soft_exec_match_count"] == 2
    assert agg["soft_exec_match_rate"] == 1.0
    assert agg["soft_f1_mean"] == 1.0


def test_error_classification_ignores_message_substrings_and_invented_procedures() -> None:
    """Syntax errors echoing keywords and invented procedures must not be hidden as unsupported."""
    bundle = ch.load_lerobot_mujoco_bundle()
    vocab = ch.extract_ontology_vocab(bundle.ontology)
    gold_rows = EXPECTED_LEROBOT_GOLD_ROWS[bundle.questions[0].id]

    syntax_queries = [
        "MATCH (d:Dataset) WHERE d.id = 'unsupported' RETURN d.id d.x",
        "MATCH (d:Dataset RETURN d.id // not supported",
        "MATCH (d:Dataset) RETURN d.id AS unsupported FOO",
    ]
    for query in syntax_queries:
        scored = ch.score_cypher_output(bundle, vocab, gold_rows, query)
        assert scored["outcome"] == "cypher_syntax_error", f"query={query!r}, got={scored}"
        assert scored["unsupported_by_engine"] is False

    invented_proc = ch.score_cypher_output(bundle, vocab, gold_rows, "CALL totally.made.up()")
    assert invented_proc["outcome"] == "runtime_error"
    assert invented_proc["unsupported_by_engine"] is False

    apoc_proc = ch.score_cypher_output(bundle, vocab, gold_rows, "CALL apoc.meta.schema()")
    assert apoc_proc["outcome"] == "unsupported_by_engine"
    assert apoc_proc["unsupported_by_engine"] is True

    # Syntax errors and invented procedures stay in exec_denominator; only apoc.* is excluded.
    agg = ch.aggregate_rows(
        [
            ch.score_cypher_output(bundle, vocab, gold_rows, syntax_queries[0]),
            invented_proc,
            apoc_proc,
        ]
    )
    assert agg["n"] == 3
    assert agg["unsupported_by_engine_count"] == 1
    assert agg["exec_denominator"] == 2


def test_dw5_snapshot_sha256_detects_tampering(tmp_path: Path) -> None:
    manifest = verify_priora_snapshot(ch.PRIORA_SNAPSHOT_DIR)
    assert manifest["snapshot_id"] == "so101-20261213-49125718560-1"

    tampered = tmp_path / "snap"
    shutil.copytree(ch.PRIORA_SNAPSHOT_DIR, tampered)
    edges_p = tampered / "edges.parquet"
    edges_p.write_bytes(edges_p.read_bytes() + b"\x00")
    with pytest.raises(ValueError, match="SHA-256 mismatch"):
        verify_priora_snapshot(tampered)


def test_dw6_recordings_hash_and_fairness_mismatch_exit_nonzero(tmp_path: Path) -> None:
    # 1. Corrupt question_set_hash -> CLI exits non-zero
    bad_hash_dir = tmp_path / "bad_hash"
    shutil.copytree(ch.RECORDINGS_DIR, bad_hash_dir)
    target = bad_hash_dir / "lerobot_mujoco.direct_text2cypher.fixture.json"
    doc = json.loads(target.read_text(encoding="utf-8"))
    doc["question_set_hash"] = "sha256:" + "0" * 64
    target.write_text(json.dumps(doc), encoding="utf-8")

    proc = subprocess.run(
        [sys.executable, str(RUN_COMPARISON), "--recordings-dir", str(bad_hash_dir), "--json-out", str(tmp_path / "o1.json")],
        capture_output=True,
        text=True,
        cwd=ROOT,
    )
    assert proc.returncode != 0
    assert "question_set_hash mismatch" in proc.stderr

    # 2. Minor 7: Missing schema_text_sha256 must be treated as mismatch & exit non-zero
    missing_sha_dir = tmp_path / "missing_sha"
    shutil.copytree(ch.RECORDINGS_DIR, missing_sha_dir)
    t2 = missing_sha_dir / "lerobot_mujoco.direct_text2cypher.fixture.json"
    d2 = json.loads(t2.read_text(encoding="utf-8"))
    d2.pop("schema_text_sha256", None)
    t2.write_text(json.dumps(d2), encoding="utf-8")

    with pytest.raises(ch.FairnessMismatchError, match="schema_text_sha256"):
        ch.run_comparison(domains=("lerobot_mujoco",), recordings_dir=missing_sha_dir)

    proc2 = subprocess.run(
        [sys.executable, str(RUN_COMPARISON), "--domains", "lerobot_mujoco", "--recordings-dir", str(missing_sha_dir), "--json-out", str(tmp_path / "o2.json")],
        capture_output=True,
        text=True,
        cwd=ROOT,
    )
    assert proc2.returncode != 0
    assert "fairness mismatch" in proc2.stderr

    # 3. Minor 7: Different temperature / model_id between arms -> non-zero exit
    diff_settings_dir = tmp_path / "diff_settings"
    shutil.copytree(ch.RECORDINGS_DIR, diff_settings_dir)
    t3 = diff_settings_dir / "lerobot_mujoco.direct_text2cypher.fixture.json"
    d3 = json.loads(t3.read_text(encoding="utf-8"))
    d3["settings"]["temperature"] = 0.7
    t3.write_text(json.dumps(d3), encoding="utf-8")

    proc3 = subprocess.run(
        [sys.executable, str(RUN_COMPARISON), "--domains", "lerobot_mujoco", "--recordings-dir", str(diff_settings_dir), "--json-out", str(tmp_path / "o3.json")],
        capture_output=True,
        text=True,
        cwd=ROOT,
    )
    assert proc3.returncode != 0
    assert "fairness mismatch" in proc3.stderr


def test_major4_fixture_labelling_pure_and_mixed() -> None:
    result = ch.run_comparison(generated_at="2026-12-14T00:00:00Z")
    # Every summary row and per_question row carries recording_kind
    assert all(r["recording_kind"] == "fixture" for r in result["summary"])
    assert all(r["recording_kind"] == "fixture" for r in result["per_question"])
    assert "records only measured values" not in result["caveat"].lower()

    md_pure = ch.render_markdown_table(result)
    assert "FIXTURE DATA WARNING" in md_pure
    assert "| Domain | Arm | Kind | N | Validated | Unsupported |" in md_pure
    assert "| lerobot_mujoco | intent_first | FIXTURE |" in md_pure
    assert "unsupported_by_engine" in md_pure

    # Mixed recording kinds (one domain live, one domain fixture) MUST still show banner + per-row markers
    mixed = copy.deepcopy(result)
    mixed["recording_kind"] = "mixed"
    mixed["summary"][0]["recording_kind"] = "live"
    mixed["summary"][1]["recording_kind"] = "live"
    mixed["summary"][2]["recording_kind"] = "fixture"
    mixed["summary"][3]["recording_kind"] = "fixture"
    md_mixed = ch.render_markdown_table(mixed)
    assert "FIXTURE DATA WARNING" in md_mixed
    assert "| lerobot_mujoco | intent_first | live |" in md_mixed
    assert "| manufacturing | intent_first | FIXTURE |" in md_mixed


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
    assert "| Domain | Arm | Kind |" in p1.stdout
    assert "FIXTURE DATA WARNING" in p1.stdout

    d1 = json.loads(out1.read_text(encoding="utf-8"))
    d2 = json.loads(out2.read_text(encoding="utf-8"))
    assert len(d1["per_question"]) == (12 + 32 + 8) * 3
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

    # Minor 9: run_all.sh live comparison arm must pass standalone --record (preserving recordings)
    import re

    run_all_text = RUN_ALL.read_text(encoding="utf-8")
    comp_block = run_all_text.split("\n    comparison)\n", 1)[1].split(";;", 1)[0]
    assert "--live" in comp_block
    assert re.search(r"(?:^|\s)--record(?:\s|\)|$)", comp_block), (
        f"missing standalone --record flag in comparison live block: {comp_block}"
    )


def test_dw8_offline_default_makes_no_network_or_client_call(
    monkeypatch: pytest.MonkeyPatch, tmp_path: Path
) -> None:
    def _forbid_network(*args, **kwargs):
        raise AssertionError("network/client call is forbidden on the default offline path")

    monkeypatch.setattr(ch, "_create_openai_client", _forbid_network)
    monkeypatch.setattr(socket, "create_connection", _forbid_network)

    out_path = tmp_path / "offline.json"
    code = rc.main(["--json-out", str(out_path)])
    assert code == 0
    doc = json.loads(out_path.read_text(encoding="utf-8"))
    assert doc["mode"] == "offline_replay"


def test_dw8_live_mode_handles_item_failure_and_still_writes_json(
    monkeypatch: pytest.MonkeyPatch, tmp_path: Path
) -> None:
    calls: list[dict] = []
    bundle = ch.load_lerobot_mujoco_bundle()
    q_by_text = {q.question: q for q in bundle.questions}
    fail_qid = bundle.questions[0].id

    class _FakeCompletions:
        def create(self, **kwargs):
            calls.append(kwargs)
            user_text = kwargs["messages"][1]["content"]
            matched_q = next(q for text, q in q_by_text.items() if text in user_text)
            # Simulate a transient per-item API error on the first direct_text2cypher item
            if "response_format" not in kwargs and matched_q.id == fail_qid:
                raise RuntimeError("simulated upstream 503 on one item")
            if "response_format" in kwargs:
                content = json.dumps(matched_q.intent)
            else:
                built = bundle.engine.build(matched_q.intent)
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
    out_json = tmp_path / "live_out.json"
    code = rc.main(
        [
            "--domains",
            "lerobot_mujoco",
            "--recordings-dir",
            str(rec_dir),
            "--json-out",
            str(out_json),
            "--live",
            "--record",
            "--model",
            "test-model-alias",
            "--temperature",
            "0.0",
            "--base-url",
            "http://127.0.0.1:4000/v1",
            "--api-key",
            "sk-test",
        ]
    )
    assert code == 0
    assert out_json.is_file()
    doc = json.loads(out_json.read_text(encoding="utf-8"))
    assert doc["mode"] == "live"
    assert doc["recording_kind"] == "live"
    failed_item = next(
        r
        for r in doc["per_question"]
        if r["arm"] == "direct_text2cypher" and r["question_id"] == fail_qid
    )
    assert failed_item["outcome"] == "runtime_error"
    assert "simulated upstream 503" in failed_item["exec_error"]
    assert (rec_dir / "lerobot_mujoco.intent_first.live.json").is_file()
    assert (rec_dir / "lerobot_mujoco.direct_text2cypher.live.json").is_file()


def test_dw9_caveat_and_no_writes_without_record_flag(tmp_path: Path) -> None:
    result = ch.run_comparison(generated_at="2026-12-14T00:00:00Z")
    assert "not an apples-to-apples" in result["caveat"].lower()

    code = rc.main(["--record", "--json-out", str(tmp_path / "x.json")])
    assert code != 0
    assert not (tmp_path / "x.json").exists()
