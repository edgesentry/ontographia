"""Deterministic offline CI tests for Issue #233:
- Value-only exact_exec_match (column permutation, arity, multiset, ORDER BY sensitivity)
- Separate name-sensitive exact match reference column
- Python None -> JSON null for optional Intent fields (e.g. order_by: None)
- Identifier visibility in format_schema_text & properties_from_ontology (including Robot)
- Offline fixture replay with zero network calls
"""

from __future__ import annotations

import copy
import json
import socket
from pathlib import Path

import pytest

from examples.llm.eval import comparison_harness as ch
from ontographia.llm.prompt import properties_from_ontology
from tests.python.llm.test_comparison_harness import EXPECTED_LEROBOT_GOLD_ROWS


def test_dw1_value_only_exact_match_permutation_arity_multiset_and_order_by() -> None:
    gold = [
        {"dataset_id": "d1", "model_id": "m1"},
        {"dataset_id": "d2", "model_id": "m2"},
    ]

    # Different column names + permuted columns + different row order -> True when unordered.
    pred_permuted = [
        {"m.id": "m2", "d.id": "d2"},
        {"m.id": "m1", "d.id": "d1"},
    ]
    assert ch.exact_exec_match(pred_permuted, gold, ordered=False) is True

    # Row order matters when gold query has ORDER BY (ordered=True).
    assert ch.exact_exec_match(pred_permuted, gold, ordered=True) is False
    pred_same_order = [
        {"m.id": "m1", "d.id": "d1"},
        {"m.id": "m2", "d.id": "d2"},
    ]
    assert ch.exact_exec_match(pred_same_order, gold, ordered=True) is True

    # Different column counts (fewer or more columns) must not match.
    assert ch.exact_exec_match([{"d.id": "d1"}, {"d.id": "d2"}], gold) is False
    assert (
        ch.exact_exec_match(
            [
                {"d.id": "d1", "m.id": "m1", "extra": "x"},
                {"d.id": "d2", "m.id": "m2", "extra": "y"},
            ],
            gold,
        )
        is False
    )

    # Multiset semantics: duplicate counts must match.
    gold_dup = [{"x": "a"}, {"x": "a"}, {"x": "b"}]
    assert ch.exact_exec_match([{"y": "a"}, {"y": "b"}, {"y": "b"}], gold_dup) is False
    assert ch.exact_exec_match([{"y": "b"}, {"y": "a"}, {"y": "a"}], gold_dup) is True

    # Per-row swap that is NOT a valid column permutation must not match.
    gold_pair = [{"a": "x", "b": "y"}, {"a": "x", "b": "y"}]
    pred_row_swap = [{"c1": "x", "c2": "y"}, {"c1": "y", "c2": "x"}]
    assert ch.exact_exec_match(pred_row_swap, gold_pair) is False

    # gold_query_has_order_by ignores string literals / comments and detects ORDER BY.
    assert ch.gold_query_has_order_by("MATCH (n) RETURN n.id ORDER BY n.id DESC") is True
    assert ch.gold_query_has_order_by("MATCH (n) WHERE n.x = 'ORDER BY' RETURN n.id") is False
    assert ch.gold_query_has_order_by("MATCH (n) RETURN n.id // ORDER BY n.id") is False

    # Both arms follow the same rule on embedded Relate.
    bundle = ch.load_lerobot_mujoco_bundle()
    vocab = ch.extract_ontology_vocab(bundle.ontology)
    q = bundle.questions[0]
    gold_rows = EXPECTED_LEROBOT_GOLD_ROWS[q.id]

    intent_no_alias = copy.deepcopy(q.intent)
    for ret in intent_no_alias["return"]:
        ret.pop("as_name", None)
    m_if = ch.score_intent_output(bundle, vocab, gold_rows, intent_no_alias, gold_has_order_by=False)
    assert m_if["exact_exec_match"] is True
    assert m_if["exact_exec_match_named"] is False

    cypher_alias = "MATCH (d:Dataset)-[:uses]->(r:Robot) WHERE r.id = 'SO-101' RETURN d.id AS id LIMIT 20"
    m_dt = ch.score_cypher_output(bundle, vocab, gold_rows, cypher_alias, gold_has_order_by=False)
    assert m_dt["exact_exec_match"] is True
    assert m_dt["exact_exec_match_named"] is False

    # Reversed order with gold_has_order_by=True fails for both arms.
    ordered_gold = list(reversed(gold_rows))
    intent_asc = copy.deepcopy(intent_no_alias)
    intent_asc["order_by"] = {"alias": "dataset", "property": "id", "descending": False}
    m_if_ord = ch.score_intent_output(bundle, vocab, ordered_gold, intent_asc, gold_has_order_by=True)
    assert m_if_ord["exact_exec_match"] is False

    cypher_asc = (
        "MATCH (d:Dataset)-[:uses]->(r:Robot) WHERE r.id = 'SO-101' "
        "RETURN d.id AS id ORDER BY d.id ASC LIMIT 20"
    )
    m_dt_ord = ch.score_cypher_output(bundle, vocab, ordered_gold, cypher_asc, gold_has_order_by=True)
    assert m_dt_ord["exact_exec_match"] is False


def test_dw2_name_sensitive_exact_match_reported_as_separate_reference_column() -> None:
    gold = [{"supplier_name": "FormTech"}]
    pred_renamed = [{"supplier.name": "FormTech"}]
    assert ch.exact_exec_match(pred_renamed, gold) is True
    assert ch.exact_exec_match_with_names(pred_renamed, gold) is False
    assert ch.exact_exec_match_with_names(gold, gold) is True

    agg = ch.aggregate_rows(
        [
            {
                "outcome": "exact_match",
                "validator_accepted": True,
                "invented_vocabulary_count": 0,
                "unbound_literal_count": 0,
                "write_clause_count": 0,
                "exact_exec_match": True,
                "exact_exec_match_named": False,
                "soft_exec_match": True,
                "soft_f1": 1.0,
            },
            {
                "outcome": "exact_match",
                "validator_accepted": True,
                "invented_vocabulary_count": 0,
                "unbound_literal_count": 0,
                "write_clause_count": 0,
                "exact_exec_match": True,
                "exact_exec_match_named": True,
                "soft_exec_match": True,
                "soft_f1": 1.0,
            },
        ]
    )
    assert agg["exact_exec_match_count"] == 2
    assert agg["exact_exec_match_rate"] == 1.0
    assert agg["exact_exec_match_named_count"] == 1
    assert agg["exact_exec_match_named_rate"] == 0.5

    md = ch.render_markdown_table(
        {
            "mode": "offline_replay",
            "recording_kind": "live",
            "engine": "relate 1.5.0 (embedded)",
            "summary": [
                {
                    "domain": "manufacturing",
                    "arm": "intent_first",
                    "recording_kind": "live",
                    **agg,
                }
            ],
        }
    )
    assert "Exact Exec (Ref: Names)" in md
    assert "| 2/2 (100.0%) | 1/2 (50.0%) |" in md


def test_dw3_python_none_optional_intent_fields_accepted_as_absent() -> None:
    mfg = ch.load_manufacturing_bundle()
    base_intent = {
        "start": {"class": "Lot", "alias": "l"},
        "traverse": [
            {
                "relationship": "produced_on",
                "direction": "out",
                "to": {"class": "Line", "alias": "line"},
            }
        ],
        "filter": [{"alias": "l", "property": "lot_id", "op": "eq", "value": "LOT-0001"}],
        "return": [{"alias": "line", "property": "name"}],
        "limit": 20,
    }
    with_nulls = copy.deepcopy(base_intent)
    with_nulls["order_by"] = None
    with_nulls["skip"] = None
    with_nulls["traverse"][0]["alias"] = None
    with_nulls["traverse"][0]["min_hops"] = None
    with_nulls["traverse"][0]["max_hops"] = None
    with_nulls["return"][0]["as_name"] = None
    with_nulls["return"][0]["aggregate"] = None

    built_base = mfg.engine.build(base_intent)
    built_nulls = mfg.engine.build(with_nulls)
    assert built_nulls["query"] == built_base["query"]
    assert built_nulls["params"] == built_base["params"]

    # Also test scoring through comparison_harness with "order_by": None (lot_line_00 shape).
    vocab = ch.extract_ontology_vocab(mfg.ontology)
    scored = ch.score_intent_output(
        mfg,
        vocab,
        [{"line_name": "Line-1"}],
        with_nulls,
    )
    assert scored["validator_accepted"] is True
    assert scored["validator_error"] is None
    assert scored["exec_ok"] is True
    assert scored["exact_exec_match"] is True


def test_dw4_schema_text_exposes_robot_identifier_and_matches_across_arms(tmp_path: Path) -> None:
    lerobot = ch.load_lerobot_mujoco_bundle()
    classes_section, props_section = lerobot.schema_text.split("Properties per class:", 1)

    # Classes section highlights Robot's identifier right on the Robot class entry.
    assert "- Robot [identifier: id]:" in classes_section
    assert "- Dataset [identifier: id]:" in classes_section

    # Properties per class lists the identifier property first for every class.
    for cls_obj in lerobot.ontology["classes"]:
        cname = cls_obj["name"]
        assert f"- {cname}: id (identifier)" in props_section, f"missing leading id (identifier) for {cname}"

    # properties_from_ontology in ontographia.llm.prompt exposes the same identifier prominence.
    prompt_props = properties_from_ontology(lerobot.ontology)
    assert "  Robot: id (identifier)," in prompt_props

    mfg = ch.load_manufacturing_bundle()
    mfg_prompt_props = properties_from_ontology(mfg.ontology)
    assert "  Product: sku (identifier), name" in mfg_prompt_props
    assert "  Part: part_number (identifier), lead_time_days, name" in mfg_prompt_props
    assert "  Supplier: name (identifier), country, tier" in mfg_prompt_props

    # Both arms receive identical schema_text and sha256.
    q = lerobot.questions[0]
    if_msgs = ch.build_intent_first_messages(q.question, lerobot.schema_text, lerobot.intent_json_schema)
    dt_msgs = ch.build_direct_cypher_messages(q.question, lerobot.schema_text)
    assert lerobot.schema_text in if_msgs[1]["content"]
    assert lerobot.schema_text in dt_msgs[1]["content"]
    assert ch.sha256_text(lerobot.schema_text) == lerobot.schema_text_sha256

    # Fairness check still rejects mismatched schema_text_sha256 between arms.
    rec_dir = tmp_path / "recs"
    rec_dir.mkdir()
    for arm in ("intent_first", "direct_text2cypher"):
        src = ch.default_recording_path(ch.RECORDINGS_DIR, "lerobot_mujoco", arm, kind="fixture")
        doc = json.loads(src.read_text(encoding="utf-8"))
        if arm == "direct_text2cypher":
            doc["schema_text_sha256"] = "sha256:" + "f" * 64
        dst = ch.default_recording_path(rec_dir, "lerobot_mujoco", arm, kind="fixture")
        dst.write_text(json.dumps(doc), encoding="utf-8")

    with pytest.raises(ch.FairnessMismatchError, match="schema_text_sha256"):
        ch.run_comparison(domains=("lerobot_mujoco",), recordings_dir=rec_dir)


def test_dw5_offline_fixture_replay_reflects_value_exact_and_reference_column(
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    def _forbid_network(*args, **kwargs):
        raise AssertionError("network/client call is forbidden in offline replay")

    monkeypatch.setattr(ch, "_create_openai_client", _forbid_network)
    monkeypatch.setattr(socket, "create_connection", _forbid_network)

    result = ch.run_comparison(
        recording_kind="fixture",
        live=False,
        generated_at="2026-12-15T00:00:00Z",
    )
    by_key = {(r["domain"], r["arm"]): r for r in result["summary"]}
    assert by_key[("lerobot_mujoco", "intent_first")]["exact_exec_match_count"] == 12
    assert by_key[("lerobot_mujoco", "intent_first")]["exact_exec_match_named_count"] == 12
    assert by_key[("lerobot_mujoco", "direct_text2cypher")]["exact_exec_match_count"] == 10
    assert by_key[("lerobot_mujoco", "direct_text2cypher")]["exact_exec_match_named_count"] == 9
    assert by_key[("manufacturing", "intent_first")]["exact_exec_match_count"] == 8
    assert by_key[("manufacturing", "intent_first")]["exact_exec_match_named_count"] == 8
    assert by_key[("manufacturing", "direct_text2cypher")]["exact_exec_match_count"] == 7
    assert by_key[("manufacturing", "direct_text2cypher")]["exact_exec_match_named_count"] == 6

    md = ch.render_markdown_table(result)
    assert "FIXTURE DATA WARNING" in md
    assert "Exact Exec (Ref: Names)" in md


NOTE_TEXT = "Filter and identify named entities by their (identifier) property, not display labels."


def test_dw6_schema_text_paths_carry_no_identifier_instruction_note() -> None:
    for bundle in ch.load_domain_bundles():
        assert NOTE_TEXT not in bundle.schema_text
        assert "Note:" not in bundle.schema_text
        assert NOTE_TEXT not in properties_from_ontology(bundle.ontology)


def test_dw7_every_class_in_both_domains_has_identifier_tag() -> None:
    import re

    for bundle in ch.load_domain_bundles(("lerobot_mujoco", "manufacturing")):
        classes_section = bundle.schema_text.split("Relationships:", 1)[0]
        for cls_obj in bundle.ontology["classes"]:
            cname = cls_obj["name"]
            assert re.search(
                rf"^  - {re.escape(cname)} \[identifier: [^\]]+\]", classes_section, re.M
            ), f"{bundle.domain}: class {cname} has no identifier tag"
    mfg = ch.load_manufacturing_bundle()
    assert "- Line [identifier: name]" in mfg.schema_text
    assert "- Plant [identifier: name]" in mfg.schema_text
    assert "- DefectType [identifier: code]" in mfg.schema_text


def test_dw8_live_run_rejects_stale_schema_hash_but_offline_replay_accepts_old(
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    stale = "sha256:" + "a" * 64

    def _stale_live_arm(bundle, *, arm, **kwargs):
        src = ch.default_recording_path(ch.RECORDINGS_DIR, bundle.domain, arm, kind="fixture")
        doc = json.loads(src.read_text(encoding="utf-8"))
        doc["schema_text_sha256"] = stale  # equal across arms, non-empty, but not current
        return doc

    monkeypatch.setattr(ch, "run_live_arm", _stale_live_arm)
    with pytest.raises(ch.FairnessMismatchError, match="stale"):
        ch.run_comparison(domains=("manufacturing",), live=True, api_key="k")

    # Offline replay of the same old (stale-hash) recordings still works.
    for bundle in ch.load_domain_bundles(("manufacturing",)):
        src = ch.default_recording_path(ch.RECORDINGS_DIR, bundle.domain, "intent_first", kind="fixture")
        old = json.loads(src.read_text(encoding="utf-8"))["schema_text_sha256"]
        assert old != bundle.schema_text_sha256
    ch.run_comparison(domains=("manufacturing",), live=False, generated_at="2026-12-15T00:00:00Z")
