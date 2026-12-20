"""Offline regression tests for deterministic value linking (issue #235)."""

from __future__ import annotations

import copy
import json
import re
import shutil
import socket
from typing import Any, Mapping

import pytest

from examples.llm.eval import comparison_harness as ch

LOOKUP_RE = re.compile(
    r"^MATCH \(n:`(?P<class>[^`]+)`\) WHERE n\.`(?P<prop>[^`]+)` = \$value RETURN count\(n\) AS c$"
)


def _fake_lookup(counts: Mapping[tuple[str, str], int], calls: list[tuple[str, dict[str, Any]]]):
    def lookup(cypher: str, params: Mapping[str, Any]) -> int:
        calls.append((cypher, dict(params)))
        match = LOOKUP_RE.match(cypher)
        assert match, cypher
        assert set(params) == {"value"}
        assert params["value"] not in cypher
        return int(counts.get((match.group("class"), match.group("prop")), 0))

    return lookup


def _product_intent(property_name: str = "name", op: str = "eq", value: Any = "SPX-100") -> dict[str, Any]:
    return {
        "start": {"class": "Product", "alias": "p"},
        "filter": [{"alias": "p", "property": property_name, "op": op, "value": value}],
        "return": [{"alias": "p", "property": "sku"}],
    }


def test_python_binding_repairs_name_to_identifier_with_fake_lookup(manufacturing_engine) -> None:
    calls: list[tuple[str, dict[str, Any]]] = []
    lookup = _fake_lookup({("Product", "sku"): 1}, calls)

    result = manufacturing_engine.link_values(_product_intent(), lookup)

    assert "error" not in result
    assert result["intent"]["filter"][0]["property"] == "sku"
    assert result["repairs"] == [
        {
            "alias": "p",
            "class": "Product",
            "original_property": "name",
            "new_property": "sku",
            "value": "SPX-100",
        }
    ]
    assert calls
    assert all("$value" in cypher for cypher, _ in calls)
    assert all("SPX-100" not in cypher for cypher, _ in calls)


def test_python_binding_present_value_is_unchanged(manufacturing_engine) -> None:
    calls: list[tuple[str, dict[str, Any]]] = []
    lookup = _fake_lookup({("Product", "name"): 1}, calls)

    result = manufacturing_engine.link_values(_product_intent(), lookup)

    assert "error" not in result
    assert result["intent"]["filter"] == _product_intent()["filter"]
    assert result["intent"]["start"] == _product_intent()["start"]
    assert result["repairs"] == []
    assert len(calls) == 1


def test_python_binding_rejects_absent_and_ambiguous_values(manufacturing_engine) -> None:
    absent = manufacturing_engine.link_values(
        _product_intent(), _fake_lookup({}, [])
    )
    assert absent["error"]["code"] == "value_not_found"
    assert absent["error"]["candidates"] == []
    assert absent["error"]["filter"] == {
        "alias": "p",
        "class": "Product",
        "property": "name",
        "value": "SPX-100",
    }

    ambiguous = manufacturing_engine.link_values(
        _product_intent(), _fake_lookup({("Product", "sku"): 2}, [])
    )
    assert ambiguous["error"]["code"] == "value_ambiguous"
    assert ambiguous["error"]["candidates"] == [
        {"class": "Product", "property": "sku", "count": 2}
    ]


def test_python_binding_never_calls_lookup_for_untouched_filters(manufacturing_engine) -> None:
    calls: list[tuple[str, dict[str, Any]]] = []
    lookup = _fake_lookup({}, calls)
    intent = _product_intent(op="neq")

    result = manufacturing_engine.link_values(intent, lookup)

    assert "error" not in result
    assert result["intent"]["filter"] == intent["filter"]
    assert result["intent"]["start"] == intent["start"]
    assert result["repairs"] == []
    assert calls == []


def test_python_engine_build_is_unchanged_by_linking_module(manufacturing_engine) -> None:
    intent = _product_intent()
    before = manufacturing_engine.build(intent)
    calls: list[tuple[str, dict[str, Any]]] = []
    linked = manufacturing_engine.link_values(
        intent, _fake_lookup({("Product", "sku"): 1}, calls)
    )
    assert linked["intent"]["filter"][0]["property"] == "sku"
    after = manufacturing_engine.build(intent)
    assert after == before
    assert "p.name = $param_0" in before["query"]


def test_value_linked_arm_repairs_lerobot_label_error_on_relate() -> None:
    bundle = ch.load_lerobot_mujoco_bundle()
    vocab = ch.extract_ontology_vocab(bundle.ontology)
    question = bundle.questions[0]
    built = bundle.engine.build(question.intent)
    gold = ch.execute_cypher_on_relate(bundle.graph, built["query"], built.get("params") or {})
    assert gold.ok

    broken = copy.deepcopy(question.intent)
    assert broken["filter"][0]["property"] == "id"
    broken["filter"][0]["property"] = "label"

    metrics = ch.score_value_linked_intent_output(bundle, vocab, gold.rows, broken)

    assert metrics["outcome"] == "exact_match"
    assert metrics["value_link_rejected"] is False
    assert metrics["value_link_error"] is None
    assert metrics["value_link_repairs"] == [
        {
            "alias": "robot",
            "class": "Robot",
            "original_property": "label",
            "new_property": "id",
            "value": "SO-101",
        }
    ]


def test_value_linked_arm_rejects_absent_value_without_user_query() -> None:
    bundle = ch.load_lerobot_mujoco_bundle()
    vocab = ch.extract_ontology_vocab(bundle.ontology)
    question = bundle.questions[0]
    built = bundle.engine.build(question.intent)
    gold = ch.execute_cypher_on_relate(bundle.graph, built["query"], built.get("params") or {})
    assert gold.ok

    broken = copy.deepcopy(question.intent)
    broken["filter"][0]["value"] = "NO-SUCH-ROBOT"
    metrics = ch.score_value_linked_intent_output(bundle, vocab, gold.rows, broken)

    assert metrics["outcome"] == "value_link_rejected"
    assert metrics["validator_accepted"] is False
    assert metrics["value_link_rejected"] is True
    assert metrics["value_link_error"]["code"] == "value_not_found"
    assert metrics["value_link_error"]["candidates"] == []
    assert metrics["exec_ok"] is False
    assert metrics["exec_error"] is None


def test_comparison_value_linking_arm_counts_repairs_and_rejections(tmp_path) -> None:
    recordings_dir = tmp_path / "recordings"
    recordings_dir.mkdir()
    for arm in ("intent_first", "direct_text2cypher"):
        shutil.copy(
            ch.default_recording_path(ch.RECORDINGS_DIR, "lerobot_mujoco", arm, kind="fixture"),
            ch.default_recording_path(recordings_dir, "lerobot_mujoco", arm, kind="fixture"),
        )

    intent_path = ch.default_recording_path(
        recordings_dir, "lerobot_mujoco", "intent_first", kind="fixture"
    )
    recording = json.loads(intent_path.read_text(encoding="utf-8"))
    recording["outputs"]["lm_01_datasets_using_so101"]["intent"]["filter"][0]["property"] = "label"
    recording["outputs"]["lm_02_sim_assets_describing_so101"]["intent"]["filter"][0]["value"] = (
        "NO-SUCH-ROBOT"
    )
    intent_path.write_text(json.dumps(recording), encoding="utf-8")

    result = ch.run_comparison(
        domains=("lerobot_mujoco",),
        recordings_dir=recordings_dir,
        generated_at="2026-12-15T00:00:00Z",
    )
    summary = next(
        row for row in result["summary"] if row["arm"] == "intent_first+value_linking"
    )
    assert summary["value_link_repair_count"] == 1
    assert summary["value_link_rejected_count"] == 1

    rows = {
        row["question_id"]: row
        for row in result["per_question"]
        if row["arm"] == "intent_first+value_linking"
    }
    assert rows["lm_01_datasets_using_so101"]["value_link_repairs"][0]["new_property"] == "id"
    assert rows["lm_01_datasets_using_so101"]["outcome"] == "exact_match"
    assert rows["lm_02_sim_assets_describing_so101"]["value_link_rejected"] is True
    assert rows["lm_02_sim_assets_describing_so101"]["outcome"] == "value_link_rejected"
    assert rows["lm_02_sim_assets_describing_so101"]["value_link_error"]["code"] == "value_not_found"

    for arm in ("intent_first", "direct_text2cypher"):
        other = next(row for row in result["summary"] if row["arm"] == arm)
        assert other["value_link_repair_count"] == 0
        assert other["value_link_rejected_count"] == 0


def test_comparison_reports_value_linking_arm_and_legacy_rows_are_unchanged() -> None:
    result = ch.run_comparison(
        domains=("lerobot_mujoco",), generated_at="2026-12-15T00:00:00Z"
    )
    by_arm = {
        row["arm"]: row
        for row in result["summary"]
        if row["domain"] == "lerobot_mujoco"
    }
    assert set(by_arm) == {"intent_first", "intent_first+value_linking", "direct_text2cypher"}
    for row in by_arm.values():
        assert "value_link_repair_count" in row
        assert "value_link_rejected_count" in row
    assert by_arm["intent_first"]["value_link_repair_count"] == 0
    assert by_arm["intent_first"]["value_link_rejected_count"] == 0
    assert by_arm["direct_text2cypher"]["value_link_repair_count"] == 0
    assert by_arm["direct_text2cypher"]["value_link_rejected_count"] == 0

    rows = [r for r in result["per_question"] if r["domain"] == "lerobot_mujoco"]
    assert len(rows) == 12 * 3
    assert all("value_link_repairs" in row for row in rows)
    assert all("value_link_rejected" in row for row in rows)
    assert all("value_link_error" in row for row in rows)

    # Recompute the two pre-existing arms through the original scoring functions
    # and compare every pre-existing summary field. The two new count fields are
    # the only permitted schema additions.
    bundle = ch.load_lerobot_mujoco_bundle()
    vocab = ch.extract_ontology_vocab(bundle.ontology)
    ignored = {"value_link_repair_count", "value_link_rejected_count"}
    for arm in ("intent_first", "direct_text2cypher"):
        recording = ch.load_and_verify_recording(
            ch.default_recording_path(ch.RECORDINGS_DIR, bundle.domain, arm, kind="fixture"),
            bundle,
            expected_arm=arm,
        )
        legacy_rows = []
        for question in bundle.questions:
            built = bundle.engine.build(question.intent)
            gold = ch.execute_cypher_on_relate(
                bundle.graph, built["query"], built.get("params") or {}
            )
            assert gold.ok
            entry = recording["outputs"][question.id]
            if arm == "intent_first":
                metrics = ch.score_intent_output(
                    bundle,
                    vocab,
                    gold.rows,
                    entry.get("intent"),
                    gold_has_order_by=ch.gold_query_has_order_by(str(built["query"])),
                )
            else:
                metrics = ch.score_cypher_output(
                    bundle,
                    vocab,
                    gold.rows,
                    entry.get("cypher"),
                    entry.get("params"),
                    gold_has_order_by=ch.gold_query_has_order_by(str(built["query"])),
                )
            legacy_rows.append(metrics)
        expected = {
            "domain": bundle.domain,
            "arm": arm,
            "recording_kind": "fixture",
            "model_id": str(recording["model_id"]),
            **ch.aggregate_rows(legacy_rows),
        }
        actual_filtered = {k: v for k, v in by_arm[arm].items() if k not in ignored}
        expected_filtered = {k: v for k, v in expected.items() if k not in ignored}
        assert actual_filtered == expected_filtered

    markdown = ch.render_markdown_table(result)
    assert "Value Repairs" in markdown
    assert "Value Rejects" in markdown
    assert "intent_first+value_linking" in markdown

    # The report remains JSON-serializable with machine-readable value-link fields.
    json.dumps(result, sort_keys=True)


def test_offline_replay_of_recorded_2026_12_15_intents_through_value_linking_arm(
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    """Replay the recorded 2026-12-15 Intent outputs through the new arm offline."""

    def _forbid_network(*args, **kwargs):
        raise AssertionError("network/client call is forbidden in offline replay")

    monkeypatch.setattr(ch, "_create_openai_client", _forbid_network)
    monkeypatch.setattr(socket, "create_connection", _forbid_network)

    kwargs = {
        "domains": ("lerobot_mujoco", "manufacturing"),
        "recording_kind": "live",
        "live": False,
        "generated_at": "2026-12-15T00:00:00Z",
    }
    first = ch.run_comparison(**kwargs)
    second = ch.run_comparison(**kwargs)
    assert json.dumps(first, sort_keys=True) == json.dumps(second, sort_keys=True)

    assert first["mode"] == "offline_replay"
    assert first["recording_kind"] == "live"
    for domain in ("lerobot_mujoco", "manufacturing"):
        fairness = first["fairness"]["domains"][domain]
        assert fairness["intent_first_recorded_date"] == "2026-12-15"
        assert fairness["direct_text2cypher_recorded_date"] == "2026-12-15"
        assert fairness["intent_first_model_id"] == "gemini-3.8-flash"
        assert fairness["direct_text2cypher_model_id"] == "gemini-3.8-flash"
        assert fairness["same_schema_text"] is True

    by_key = {(row["domain"], row["arm"]): row for row in first["summary"]}
    expected_keys = {
        (domain, arm)
        for domain in ("lerobot_mujoco", "manufacturing")
        for arm in ("intent_first", "direct_text2cypher", "intent_first+value_linking")
    }
    assert set(by_key) == expected_keys
    for row in by_key.values():
        assert row["recording_kind"] == "live"
        assert row["model_id"] == "gemini-3.8-flash"

    linked_lerobot = by_key[("lerobot_mujoco", "intent_first+value_linking")]
    assert linked_lerobot["value_link_repair_count"] == 10
    assert linked_lerobot["value_link_rejected_count"] == 0
    assert linked_lerobot["exact_exec_match_count"] == 3
    assert by_key[("lerobot_mujoco", "intent_first")]["exact_exec_match_count"] == 1
    assert by_key[("lerobot_mujoco", "intent_first")]["value_link_repair_count"] == 0
    assert by_key[("lerobot_mujoco", "intent_first")]["value_link_rejected_count"] == 0
    linked_manufacturing = by_key[("manufacturing", "intent_first+value_linking")]
    assert linked_manufacturing["value_link_repair_count"] == 0
    assert linked_manufacturing["value_link_rejected_count"] == 0

    rows = {
        row["question_id"]: row
        for row in first["per_question"]
        if row["arm"] == "intent_first+value_linking"
    }
    repaired = rows["lm_01_datasets_using_so101"]
    assert repaired["value_link_repairs"] == [
        {
            "alias": "r",
            "class": "Robot",
            "original_property": "label",
            "new_property": "id",
            "value": "SO-101",
        }
    ]
    assert repaired["value_link_rejected"] is False
    assert repaired["value_link_error"] is None
    assert repaired["exec_ok"] is True

    markdown = ch.render_markdown_table(first)
    assert "intent_first+value_linking" in markdown
    assert "Value Repairs" in markdown
    assert "Value Rejects" in markdown


def test_python_binding_reports_no_identifier_declared(tmp_path: Path) -> None:
    linkml = tmp_path / "no_id.linkml.yaml"
    linkml.write_text(
        """id: https://example.org/no-id
name: no_id
default_range: string
classes:
  Robot:
    slots:
      - id
      - label
slots:
  id:
    range: string
  label:
    range: string
""",
        encoding="utf-8",
    )
    import ontographia

    engine = ontographia.Engine.load(str(linkml))
    intent = {
        "start": {"class": "Robot", "alias": "r"},
        "filter": [{"alias": "r", "property": "label", "op": "eq", "value": "SO-101"}],
        "return": [{"alias": "r", "property": "id"}],
    }
    res = engine.link_values(intent, _fake_lookup({("Robot", "id"): 1}, []))
    assert res["error"]["code"] == "no_identifier_declared"
    assert res["error"]["candidates"] == [{"class": "Robot", "property": "id", "count": 1}]
