"""Parity check: migrated LinkML ontologies match pre-migration outputs."""

from __future__ import annotations

import json
from pathlib import Path

import ontographia
import pytest

from llm.eval.distractor import generate_distractor_ontology
from llm.eval.gold import build_gold_cases, make_silent_wrong_intent
from llm.eval.schema_convert import convert_schema_to_linkml

ROOT = Path(__file__).resolve().parents[3]
BASELINE_PATH = ROOT / "examples" / "llm" / "eval" / "baselines" / "linkml_migration_parity.json"

DOMAINS = {
    "manufacturing": ROOT / "examples" / "manufacturing.linkml.yaml",
    "movies": ROOT / "examples" / "movies.linkml.yaml",
    "part_usage": ROOT / "examples" / "part_usage.linkml.yaml",
    "link_evidence": ROOT / "examples" / "link_evidence.linkml.yaml",
    "plm": ROOT / "examples" / "plm" / "plm.linkml.yaml",
}


def _load_baseline() -> dict:
    return json.loads(BASELINE_PATH.read_text(encoding="utf-8"))


def test_example_intents_parity_across_dialects() -> None:
    baseline = _load_baseline()
    engines = {name: ontographia.Engine.load(str(path)) for name, path in DOMAINS.items()}

    for case in baseline["intent_cases"]:
        intent_obj = json.loads((ROOT / case["intent_file"]).read_text(encoding="utf-8"))
        engine = engines[case["domain"]]
        for dialect, expected in case["outputs"].items():
            assert expected["ok"]
            result = engine.build(intent_obj, dialect=dialect)
            assert result["query"] == expected["query"], f"{case['id']} ({dialect}) query drift"
            assert result["params"] == expected["params"], f"{case['id']} ({dialect}) params drift"


def test_eval_gold_and_corrupt_intents_parity() -> None:
    baseline = _load_baseline()
    engine = ontographia.Engine.load(str(DOMAINS["manufacturing"]))
    gold_by_id = {gc.id: gc for gc in build_gold_cases()}

    for entry in baseline["eval_cases"]:
        gc = gold_by_id[entry["id"]]
        result = engine.build(gc.intent, dialect="cypher25")
        assert result["query"] == entry["valid"]["query"], f"{entry['id']} query drift"
        assert result["params"] == entry["valid"]["params"], f"{entry['id']} params drift"

        if "corrupt_rejected" in entry and gc.corrupt_target is not None:
            wrong = make_silent_wrong_intent(gc.intent, gc.corrupt_target)
            assert wrong is not None
            with pytest.raises(ValueError) as exc_info:
                engine.build(wrong, dialect="cypher25")
            assert str(exc_info.value) in entry["corrupt_rejected"]["error"]


def test_distractor_and_schema_convert_emit_valid_linkml() -> None:
    for profile in ("small", "mid", "large"):
        yaml_bytes, stats = generate_distractor_ontology(profile)
        engine = ontographia.Engine.from_bytes(yaml_bytes, "manufacturing.linkml.yaml")
        ont = engine.ontology_json()
        assert len(ont["properties"]) == stats["properties"]

    sample_schema = (
        "Node properties:\n"
        "- **Person**\n"
        "  - `name`: STRING\n"
        "- **Movie**\n"
        "  - `title`: STRING\n"
        "The relationships:\n"
        "(:Person)-[:ACTED_IN]->(:Movie)\n"
    )
    converted = convert_schema_to_linkml(sample_schema)
    engine = ontographia.Engine.from_bytes(converted.yaml_text.encode("utf-8"), "demo.linkml.yaml")
    ont = engine.ontology_json()
    assert {c["name"] for c in ont["classes"]} == {"Movie", "Person"}
    assert {r["name"] for r in ont["relationships"]} == {"ACTED_IN"}
