from __future__ import annotations

import json
from typing import Sequence

import ontographia

from examples.llm.eval.gold import build_gold_cases
from examples.llm.eval.relate_executor import RelateGraphSource, verify_priora_snapshot

from .constants import (
    LEROBOT_LARGE_HARD_QUESTIONS_PATH,
    LEROBOT_LARGE_QUESTIONS_PATH,
    LEROBOT_QUESTIONS_PATH,
    MANUFACTURING_GRAPH_PATH,
    MANUFACTURING_ONTOLOGY_PATH,
    PRIORA_LARGE_ONTOLOGY_PATH,
    PRIORA_LARGE_SNAPSHOT_DIR,
    PRIORA_ONTOLOGY_PATH,
    PRIORA_SNAPSHOT_DIR,
    TRACK_A_SPLIT_PATH,
)
from .models import DomainBundle, EvalQuestion
from .schema import compute_question_set_hash, format_schema_text, sha256_text


def _question_from_json(item: dict) -> EvalQuestion:
    intent = item.get("intent")
    return EvalQuestion(
        id=str(item["id"]),
        question=str(item["question"]),
        intent=dict(intent) if isinstance(intent, dict) else None,
        expected_rejection=bool(item.get("expected_rejection", False)),
        category=str(item.get("category") or ""),
    )


def load_lerobot_mujoco_bundle() -> DomainBundle:
    engine = ontographia.Engine.load(str(PRIORA_ONTOLOGY_PATH))
    ontology = engine.ontology_json()
    intent_schema = engine.intent_json_schema()
    if isinstance(intent_schema, str):
        intent_schema = json.loads(intent_schema)
    schema_text = format_schema_text(ontology)

    qdoc = json.loads(LEROBOT_QUESTIONS_PATH.read_text(encoding="utf-8"))
    questions = tuple(_question_from_json(item) for item in qdoc["questions"])
    snap_manifest = verify_priora_snapshot(PRIORA_SNAPSHOT_DIR)
    graph = RelateGraphSource(kind="priora_snapshot", path=PRIORA_SNAPSHOT_DIR)
    attr_path = PRIORA_SNAPSHOT_DIR / "attribution.json"
    snap_meta = (
        json.loads(attr_path.read_text(encoding="utf-8"))
        if attr_path.is_file()
        else snap_manifest
    )
    return DomainBundle(
        domain="lerobot_mujoco",
        ontology_path=PRIORA_ONTOLOGY_PATH,
        engine=engine,
        ontology=ontology,
        intent_json_schema=intent_schema,
        schema_text=schema_text,
        schema_text_sha256=sha256_text(schema_text),
        questions=questions,
        question_set_hash=compute_question_set_hash(questions),
        graph=graph,
        snapshot_metadata=snap_meta,
    )


def load_lerobot_mujoco_large_bundle() -> DomainBundle:
    engine = ontographia.Engine.load(str(PRIORA_LARGE_ONTOLOGY_PATH))
    ontology = engine.ontology_json()
    intent_schema = engine.intent_json_schema()
    if isinstance(intent_schema, str):
        intent_schema = json.loads(intent_schema)
    schema_text = format_schema_text(ontology)

    qdoc = json.loads(LEROBOT_LARGE_QUESTIONS_PATH.read_text(encoding="utf-8"))
    questions = tuple(_question_from_json(item) for item in qdoc["questions"])
    snap_manifest = verify_priora_snapshot(PRIORA_LARGE_SNAPSHOT_DIR)
    metadata_path = PRIORA_LARGE_SNAPSHOT_DIR / "fixture_metadata.json"
    snap_meta = (
        json.loads(metadata_path.read_text(encoding="utf-8"))
        if metadata_path.is_file()
        else snap_manifest
    )
    graph = RelateGraphSource(kind="priora_snapshot", path=PRIORA_LARGE_SNAPSHOT_DIR)
    return DomainBundle(
        domain="lerobot_mujoco_large",
        ontology_path=PRIORA_LARGE_ONTOLOGY_PATH,
        engine=engine,
        ontology=ontology,
        intent_json_schema=intent_schema,
        schema_text=schema_text,
        schema_text_sha256=sha256_text(schema_text),
        questions=questions,
        question_set_hash=compute_question_set_hash(questions),
        graph=graph,
        snapshot_metadata=snap_meta,
    )


def load_lerobot_mujoco_large_hard_bundle() -> DomainBundle:
    engine = ontographia.Engine.load(str(PRIORA_LARGE_ONTOLOGY_PATH))
    ontology = engine.ontology_json()
    intent_schema = engine.intent_json_schema()
    if isinstance(intent_schema, str):
        intent_schema = json.loads(intent_schema)
    schema_text = format_schema_text(ontology)

    qdoc = json.loads(LEROBOT_LARGE_HARD_QUESTIONS_PATH.read_text(encoding="utf-8"))
    questions = tuple(_question_from_json(item) for item in qdoc["questions"])
    snap_manifest = verify_priora_snapshot(PRIORA_LARGE_SNAPSHOT_DIR)
    metadata_path = PRIORA_LARGE_SNAPSHOT_DIR / "fixture_metadata.json"
    snap_meta = (
        json.loads(metadata_path.read_text(encoding="utf-8"))
        if metadata_path.is_file()
        else snap_manifest
    )
    graph = RelateGraphSource(kind="priora_snapshot", path=PRIORA_LARGE_SNAPSHOT_DIR)
    return DomainBundle(
        domain="lerobot_mujoco_large_hard",
        ontology_path=PRIORA_LARGE_ONTOLOGY_PATH,
        engine=engine,
        ontology=ontology,
        intent_json_schema=intent_schema,
        schema_text=schema_text,
        schema_text_sha256=sha256_text(schema_text),
        questions=questions,
        question_set_hash=compute_question_set_hash(questions),
        graph=graph,
        snapshot_metadata=snap_meta,
    )


def load_manufacturing_bundle() -> DomainBundle:
    engine = ontographia.Engine.load(str(MANUFACTURING_ONTOLOGY_PATH))
    ontology = engine.ontology_json()
    intent_schema = engine.intent_json_schema()
    if isinstance(intent_schema, str):
        intent_schema = json.loads(intent_schema)
    schema_text = format_schema_text(ontology)

    split = json.loads(TRACK_A_SPLIT_PATH.read_text(encoding="utf-8"))
    test_ids = list(split["partitions"]["test"])
    by_id = {c.id: c for c in build_gold_cases()}
    questions = tuple(
        EvalQuestion(id=by_id[qid].id, question=by_id[qid].question, intent=dict(by_id[qid].intent))
        for qid in test_ids
        if qid in by_id
    )
    graph = RelateGraphSource(kind="json_graph", path=MANUFACTURING_GRAPH_PATH)
    return DomainBundle(
        domain="manufacturing",
        ontology_path=MANUFACTURING_ONTOLOGY_PATH,
        engine=engine,
        ontology=ontology,
        intent_json_schema=intent_schema,
        schema_text=schema_text,
        schema_text_sha256=sha256_text(schema_text),
        questions=questions,
        question_set_hash=compute_question_set_hash(questions),
        graph=graph,
        snapshot_metadata=None,
    )


def load_domain_bundles(
    domains: Sequence[str] = ("lerobot_mujoco", "lerobot_mujoco_large", "manufacturing"),
) -> list[DomainBundle]:
    loaders = {
        "lerobot_mujoco": load_lerobot_mujoco_bundle,
        "lerobot_mujoco_large": load_lerobot_mujoco_large_bundle,
        "lerobot_mujoco_large_hard": load_lerobot_mujoco_large_hard_bundle,
        "manufacturing": load_manufacturing_bundle,
    }
    bundles: list[DomainBundle] = []
    for d in domains:
        if d not in loaders:
            raise ValueError(f"unknown domain: {d!r} (expected one of {sorted(loaders)})")
        bundles.append(loaders[d]())
    return bundles
