"""Deterministic tests for Text2Cypher -> LinkML schema conversion."""

from __future__ import annotations

import ontographia

from llm.eval.schema_convert import convert_schema_to_linkml


def test_schema_convert_preserves_conflicting_property_ranges_and_rel_name_collisions() -> None:
    schema = (
        "Node properties:\n"
        "- **Person**\n"
        "  - `name`: STRING\n"
        "  - `born`: INTEGER\n"
        "- **Movie**\n"
        "  - `name`: INTEGER\n"
        "  - `born`: STRING\n"
        "The relationships:\n"
        "(:Person)-[:born]->(:Movie)\n"
    )

    result = convert_schema_to_linkml(schema)
    engine = ontographia.Engine.from_bytes(
        result.yaml_text.encode("utf-8"),
        "collision.linkml.yaml",
    )
    ont = engine.ontology_json()

    assert {c["name"] for c in ont["classes"]} == {"Movie", "Person"}

    person_props = {
        p["name"]: p["datatype"] for p in ont["properties"] if p["owner_class"] == "Person"
    }
    movie_props = {
        p["name"]: p["datatype"] for p in ont["properties"] if p["owner_class"] == "Movie"
    }

    # Person keeps string name and integer born.
    assert len(person_props) == 2
    assert set(person_props.values()) == {"string", "integer"}
    assert person_props["name"] == "string"
    assert person_props["born"] == "integer"

    # Movie keeps its distinct datatypes (integer for name, string for born) rather than
    # silently inheriting Person's global slot ranges.
    assert len(movie_props) == 2
    movie_name_props = {k: v for k, v in movie_props.items() if "name" in k}
    movie_born_props = {k: v for k, v in movie_props.items() if "born" in k}
    assert list(movie_name_props.values()) == ["integer"]
    assert list(movie_born_props.values()) == ["string"]

    # The (:Person)-[:born]->(:Movie) relationship is preserved instead of silently dropped.
    assert len(ont["relationships"]) == 1
    rel = ont["relationships"][0]
    assert rel["from_class"] == "Person"
    assert rel["to_class"] == "Movie"
    assert "born" in rel["name"]

    # Explicit warnings record the range conflicts and relationship name collision.
    assert any("Movie.name" in w for w in result.warnings), result.warnings
    assert any("Movie.born" in w for w in result.warnings), result.warnings
    assert any("relationship" in w and "born" in w for w in result.warnings), result.warnings
