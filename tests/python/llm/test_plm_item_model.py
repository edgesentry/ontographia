"""Deterministic offline tests for the PLM Item/Material/Revision/Substance model.

Verifies on embedded Relate (no Neo4j server):
(a) 05_residual_risk.json returns all 4 affected items (Part + Assemblies),
    with expected rows derived independently from fixture AFFECTS edges;
(b) Revision and Substance have no part_number and are not subclasses of Item,
    while Substance remains reachable via CONTAINS and CONSUMES and every
    fixture edge conforms to the narrowest declared relationship range;
(c) All other PLM intents (01..04) preserve exact row-set equality on Relate.
"""

from __future__ import annotations

import json
from pathlib import Path
from typing import Any

import ontographia
import pytest

from examples.llm.eval.relate_executor import RelateGraphSource, execute_cypher_on_relate

ROOT = Path(__file__).resolve().parents[3]
PLM_ONTOLOGY = ROOT / "examples" / "plm" / "plm.linkml.yaml"
PLM_FIXTURE = ROOT / "examples" / "plm" / "fixtures" / "deskfan_eol.graph.json"
PLM_INTENTS_DIR = ROOT / "examples" / "plm" / "intents"


def _sorted_rows(rows: list[dict[str, Any]]) -> list[dict[str, Any]]:
    return sorted(rows, key=lambda r: json.dumps(r, sort_keys=True, ensure_ascii=False))


def _ancestors(classes_by_name: dict[str, dict[str, Any]], cls: str) -> set[str]:
    visited: set[str] = {cls}
    stack = [cls]
    while stack:
        cur = stack.pop()
        for parent in classes_by_name[cur].get("super_classes", []):
            if parent not in visited:
                visited.add(parent)
                stack.append(parent)
    return visited


def _load_fixture() -> dict[str, Any]:
    return json.loads(PLM_FIXTURE.read_text(encoding="utf-8"))


def test_plm_residual_risk_returns_all_affected_items_on_relate() -> None:
    """05_residual_risk returns all 4 items affected by DEMO-ECO-FAN-01 (Part + Assemblies)."""
    fixture = _load_fixture()
    nodes_by_id = {n["id"]: n for n in fixture["nodes"]}

    # Derive expected rows independently from fixture nodes + AFFECTS edges.
    open_ecos = [
        n
        for n in fixture["nodes"]
        if "ECO" in n["labels"]
        and n["properties"].get("eco_id") == "DEMO-ECO-FAN-01"
        and n["properties"].get("status") == "open"
    ]
    assert len(open_ecos) == 1
    eco = open_ecos[0]

    affected_nodes = [
        nodes_by_id[e["to"]]
        for e in fixture["edges"]
        if e["type"] == "AFFECTS" and e["from"] == eco["id"]
    ]
    assert len(affected_nodes) == 4
    affected_primary_labels = {n["labels"][0] for n in affected_nodes}
    assert affected_primary_labels == {"Part", "Assembly"}

    expected_rows = [
        {
            "eco_id": eco["properties"]["eco_id"],
            "eco_status": eco["properties"]["status"],
            "affected_part_number": target["properties"]["part_number"],
            "affected_name": target["properties"]["name"],
        }
        for target in affected_nodes
    ]

    engine = ontographia.Engine.load(str(PLM_ONTOLOGY))
    intent = json.loads((PLM_INTENTS_DIR / "05_residual_risk.json").read_text(encoding="utf-8"))
    assert intent["traverse"][0]["to"]["class"] == "Item"

    built = engine.build(intent, dialect="cypher25")
    res = execute_cypher_on_relate(
        RelateGraphSource(kind="json_graph", path=PLM_FIXTURE),
        built["query"],
        built["params"],
    )
    assert res.ok, f"Relate execution failed: {res.error_kind}: {res.error}"
    assert _sorted_rows(res.rows) == _sorted_rows(expected_rows)


def test_plm_item_hierarchy_and_non_item_classes() -> None:
    """Part/Assembly share Item (part_number+name); Revision & Substance are not Items."""
    engine = ontographia.Engine.load(str(PLM_ONTOLOGY))
    ont = engine.ontology_json()
    classes_by_name = {c["name"]: c for c in ont["classes"]}
    rels_by_name = {r["name"]: r for r in ont["relationships"]}

    # Part and Assembly share Item as superclass; Item owns part_number (identifier) and name.
    assert "Item" in classes_by_name["Part"].get("super_classes", [])
    assert "Item" in classes_by_name["Assembly"].get("super_classes", [])
    item_props = {p["name"]: p for p in ont["properties"] if p["owner_class"] == "Item"}
    assert "part_number" in item_props
    assert item_props["part_number"]["identifier"] is True
    assert item_props["part_number"]["required"] is True
    assert "name" in item_props

    # Revision and Substance are NOT subclasses of Item and have no part_number.
    for non_item in ("Revision", "Substance"):
        ancestors = _ancestors(classes_by_name, non_item)
        assert "Item" not in ancestors, f"{non_item} must not inherit from Item: {ancestors}"
        effective_props = {
            p["name"] for p in ont["properties"] if p["owner_class"] in ancestors
        }
        assert "part_number" not in effective_props, (
            f"{non_item} must not have part_number: {effective_props}"
        )

        # Validator rejects querying part_number on Revision or Substance.
        bad_intent = {
            "start": {"class": non_item, "alias": "x"},
            "traverse": [],
            "filter": [],
            "return": [{"alias": "x", "property": "part_number", "as_name": "pn"}],
            "limit": 10,
        }
        with pytest.raises(ValueError, match="part_number"):
            engine.build(bad_intent, dialect="cypher25")

    # Revision stays linked from Item via HAS_REVISION.
    assert rels_by_name["HAS_REVISION"]["from_class"] == "Item"
    assert rels_by_name["HAS_REVISION"]["to_class"] == "Revision"

    # Substance remains reachable via CONTAINS and CONSUMES without being an Item.
    contains_substance = {
        "start": {"class": "Part", "alias": "p"},
        "traverse": [
            {
                "relationship": "CONTAINS",
                "direction": "out",
                "to": {"class": "Substance", "alias": "s"},
            }
        ],
        "filter": [],
        "return": [{"alias": "s", "property": "cas_number", "as_name": "cas"}],
        "limit": 10,
    }
    assert "[:CONTAINS]->(s:Substance)" in engine.build(contains_substance)["query"]

    consumes_substance = {
        "start": {"class": "Operation", "alias": "op"},
        "traverse": [
            {
                "relationship": "CONSUMES",
                "direction": "out",
                "to": {"class": "Substance", "alias": "s"},
            }
        ],
        "filter": [],
        "return": [{"alias": "s", "property": "cas_number", "as_name": "cas"}],
        "limit": 10,
    }
    assert "[:CONSUMES]->(s:Substance)" in engine.build(consumes_substance)["query"]

    # AFFECTS, ALTERNATE_OF, PRODUCES target Item (not Material/Revision/Substance).
    for rel_name in ("AFFECTS", "ALTERNATE_OF", "PRODUCES"):
        assert rels_by_name[rel_name]["to_class"] == "Item"

    # Every edge in deskfan_eol.graph.json conforms to the declared from_class/to_class.
    fixture = _load_fixture()
    nodes_by_id = {n["id"]: n for n in fixture["nodes"]}
    for edge in fixture["edges"]:
        rel = rels_by_name[edge["type"]]
        src_labels = nodes_by_id[edge["from"]]["labels"]
        dst_labels = nodes_by_id[edge["to"]]["labels"]
        src_ancestors = set().union(*(_ancestors(classes_by_name, lbl) for lbl in src_labels))
        dst_ancestors = set().union(*(_ancestors(classes_by_name, lbl) for lbl in dst_labels))
        assert rel["from_class"] in src_ancestors, f"edge {edge} violates from_class {rel}"
        assert rel["to_class"] in dst_ancestors, f"edge {edge} violates to_class {rel}"


def test_plm_other_intents_row_set_parity_on_relate() -> None:
    """PLM intents 01..04 preserve exact row sets on embedded Relate."""
    fixture = _load_fixture()
    nodes_by_id = {n["id"]: n for n in fixture["nodes"]}
    edges = fixture["edges"]

    # Derive expected row sets independently from fixture structure.
    assemblies_containing_brkt01 = [
        nodes_by_id[e["from"]]
        for e in edges
        if e["type"] == "CONTAINS"
        and e["to"] == "DEMO-BRKT-01"
        and "Assembly" in nodes_by_id[e["from"]]["labels"]
    ]
    expected_by_intent: dict[str, list[dict[str, Any]]] = {
        "01_affected_products.json": [
            {
                "part_number": a["properties"]["part_number"],
                "name": a["properties"]["name"],
            }
            for a in assemblies_containing_brkt01
        ],
        "02_affected_bop.json": [
            {
                "operation_name": nodes_by_id[e["from"]]["properties"]["name"],
                "work_center_name": nodes_by_id[e["to"]]["properties"]["name"],
            }
            for e in edges
            if e["type"] == "PERFORMED_AT" and e["from"] == "OP-BRKT-MOUNT"
        ],
        "03_affected_customers.json": [
            {
                "part_number": a["properties"]["part_number"],
                "customer_name": nodes_by_id[e["to"]]["properties"]["name"],
            }
            for a in assemblies_containing_brkt01
            for e in edges
            if e["type"] == "ORDERED_BY" and e["from"] == a["id"]
        ],
        "04_alternatives.json": [
            {
                "alternate_part_number": nodes_by_id[e["to"]]["properties"]["part_number"],
                "alternate_name": nodes_by_id[e["to"]]["properties"]["name"],
            }
            for e in edges
            if e["type"] == "ALTERNATE_OF" and e["from"] == "DEMO-BRKT-01"
        ],
    }

    engine = ontographia.Engine.load(str(PLM_ONTOLOGY))
    graph = RelateGraphSource(kind="json_graph", path=PLM_FIXTURE)

    for intent_name, expected_rows in expected_by_intent.items():
        intent = json.loads((PLM_INTENTS_DIR / intent_name).read_text(encoding="utf-8"))
        built = engine.build(intent, dialect="cypher25")
        res = execute_cypher_on_relate(graph, built["query"], built["params"])
        assert res.ok, f"{intent_name} failed on Relate: {res.error_kind}: {res.error}"
        assert _sorted_rows(res.rows) == _sorted_rows(expected_rows), (
            f"{intent_name} row-set mismatch: actual={res.rows} expected={expected_rows}"
        )
