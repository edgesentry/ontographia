"""Deterministic offline tests for issue #229:
- Identifier-aware schema text in comparison_harness and ontographia.llm.prompt
- Fairness invariant (both comparison arms receive identical schema_text & sha256)
- Whole-node return rejection (with count without property still allowed)
- End-to-end offline execution on embedded Relate for "Which datasets use the SO-101 robot?"
"""

from __future__ import annotations

import json
import re
from pathlib import Path

import jsonschema
import ontographia
import pytest

from examples.llm.eval import comparison_harness as ch
from examples.llm.eval.relate_executor import execute_cypher_on_relate
from ontographia.llm.prompt import build_initial_user_message, properties_from_ontology
from tests.python.llm.test_comparison_harness import (
    EXPECTED_LEROBOT_GOLD_ROWS,
    _sorted_rows,
)


def _line_for_class(text: str, class_name: str) -> str:
    section = text.split("Properties per class:", 1)[-1]
    pattern = re.compile(rf"^\s*(?:-\s*)?{re.escape(class_name)}:\s*(.+)$", re.MULTILINE)
    m = pattern.search(section)
    assert m is not None, f"class {class_name!r} not found in:\n{section}"
    return m.group(0)


def test_schema_text_marks_identifier_for_robot_id_and_supplier_name() -> None:
    lerobot = ch.load_lerobot_mujoco_bundle()
    robot_line = _line_for_class(lerobot.schema_text, "Robot")
    assert "id (identifier)" in robot_line, robot_line
    assert "label (identifier)" not in robot_line, robot_line

    # Both arms must receive the exact same schema text (same schema_text_sha256).
    q = lerobot.questions[0]
    if_msgs = ch.build_intent_first_messages(
        q.question, lerobot.schema_text, lerobot.intent_json_schema
    )
    dt_msgs = ch.build_direct_cypher_messages(q.question, lerobot.schema_text)
    assert lerobot.schema_text in if_msgs[1]["content"]
    assert lerobot.schema_text in dt_msgs[1]["content"]
    assert ch.sha256_text(lerobot.schema_text) == lerobot.schema_text_sha256

    mfg = ch.load_manufacturing_bundle()
    supplier_line = _line_for_class(mfg.schema_text, "Supplier")
    assert "name (identifier)" in supplier_line, supplier_line
    product_line = _line_for_class(mfg.schema_text, "Product")
    assert "sku (identifier)" in product_line, product_line
    assert "name (identifier)" not in product_line, product_line
    plant_line = _line_for_class(mfg.schema_text, "Plant")
    assert "name (identifier)" not in plant_line, plant_line


def test_prompt_properties_from_ontology_marks_identifier() -> None:
    lerobot = ch.load_lerobot_mujoco_bundle()
    prop_text = properties_from_ontology(lerobot.ontology)
    robot_line = _line_for_class(prop_text, "Robot")
    assert "id (identifier)" in robot_line, robot_line
    assert "label (identifier)" not in robot_line, robot_line

    msg = build_initial_user_message(
        "Which datasets use the SO-101 robot?",
        lerobot.intent_json_schema,
        ontology=lerobot.ontology,
    )
    assert "id (identifier)" in msg

    mfg = ch.load_manufacturing_bundle()
    mfg_prop_text = properties_from_ontology(mfg.ontology)
    supplier_line = _line_for_class(mfg_prop_text, "Supplier")
    assert "name (identifier)" in supplier_line, supplier_line
    plant_line = _line_for_class(mfg_prop_text, "Plant")
    assert "name (identifier)" not in plant_line, plant_line


def test_whole_node_return_rejected_and_count_allowed_via_python_engine() -> None:
    lerobot = ch.load_lerobot_mujoco_bundle()
    whole_node_intent = {
        "start": {"class": "Dataset", "alias": "d"},
        "traverse": [
            {
                "relationship": "uses",
                "direction": "out",
                "to": {"class": "Robot", "alias": "r"},
            }
        ],
        "filter": [{"alias": "r", "property": "id", "op": "eq", "value": "SO-101"}],
        "return": [{"alias": "d"}],
        "limit": 20,
    }
    with pytest.raises(ValueError) as exc_info:
        lerobot.engine.build(whole_node_intent)
    err = str(exc_info.value)
    assert "whole_node_return" in err, err
    assert "'d'" in err, err

    count_intent = dict(whole_node_intent)
    count_intent["return"] = [{"alias": "d", "aggregate": "count", "as_name": "n"}]
    built = lerobot.engine.build(count_intent)
    assert "count(d) AS n" in built["query"]


def test_so101_datasets_e2e_offline_on_relate() -> None:
    lerobot = ch.load_lerobot_mujoco_bundle()
    q = next(
        item
        for item in lerobot.questions
        if item.id == "lm_01_datasets_using_so101"
    )
    assert "SO-101" in q.question

    # Schema text tells the model that `id` identifies Robot.
    robot_line = _line_for_class(lerobot.schema_text, "Robot")
    assert "id (identifier)" in robot_line, robot_line

    # Model writes an Intent filtering Robot.id = 'SO-101' and returning scalar Dataset.id.
    intent = {
        "start": {"class": "Dataset", "alias": "d"},
        "traverse": [
            {
                "relationship": "uses",
                "direction": "out",
                "to": {"class": "Robot", "alias": "r"},
            }
        ],
        "filter": [{"alias": "r", "property": "id", "op": "eq", "value": "SO-101"}],
        "return": [{"alias": "d", "property": "id", "as_name": "dataset_id"}],
        "distinct": True,
        "limit": 20,
    }
    built = lerobot.engine.build(intent)
    exec_res = execute_cypher_on_relate(
        lerobot.graph, built["query"], built.get("params") or {}
    )
    assert exec_res.ok, f"Relate execution failed: {exec_res.error_kind}: {exec_res.error_message}"
    expected = EXPECTED_LEROBOT_GOLD_ROWS["lm_01_datasets_using_so101"]
    assert _sorted_rows(exec_res.rows) == _sorted_rows(expected), (
        f"rows={json.dumps(exec_res.rows, sort_keys=True)}"
    )


def test_plm_residual_risk_returns_scalar_item_properties() -> None:
    root = Path(__file__).resolve().parents[3]
    engine = ontographia.Engine.load(str(root / "examples" / "plm" / "plm.linkml.yaml"))
    intent = json.loads(
        (root / "examples" / "plm" / "intents" / "05_residual_risk.json").read_text(
            encoding="utf-8"
        )
    )
    assert all(r.get("property") for r in intent["return"]), intent["return"]
    assert not any(r.get("aggregate") == "count" for r in intent["return"]), intent["return"]
    item_props = {r["property"] for r in intent["return"] if r["alias"] == "item"}
    assert {"part_number", "name"}.issubset(item_props), item_props

    built = engine.build(intent, dialect="cypher25")
    assert "count(item)" not in built["query"], built["query"]
    assert "item.part_number" in built["query"], built["query"]
    assert "item.name" in built["query"], built["query"]


def test_com_schema_defines_and_validates_property_identifier() -> None:
    root = Path(__file__).resolve().parents[3]
    schema = json.loads((root / "schemas" / "com.schema.json").read_text(encoding="utf-8"))
    prop_def_props = schema["$defs"]["PropertyDef"]["properties"]
    assert prop_def_props.get("identifier") == {"type": "boolean", "default": False}, prop_def_props

    ont = ontographia.Engine.load(str(root / "examples" / "manufacturing.linkml.yaml")).ontology_json()
    jsonschema.validate(instance=ont, schema=schema)
    supplier_name = next(
        p for p in ont["properties"] if p["owner_class"] == "Supplier" and p["name"] == "name"
    )
    assert supplier_name["identifier"] is True
    jsonschema.validate(instance=supplier_name, schema=schema["$defs"]["PropertyDef"])
