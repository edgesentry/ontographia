"""Offline-first comparison harness: Intent-first vs direct Text2Cypher (issue #226).

Compares Ontographia's Intent-first pipeline (LLM emits Intent JSON, Engine.build
validates and compiles parameter-bound Cypher 25) against a direct Text2Cypher
arm (LLM emits Cypher directly) under identical model, temperature, question set,
and ontology schema text.

Default mode is 100% offline: it replays committed per-question recordings,
rejects any recording whose question-set hash or fairness metadata mismatches,
executes queries on embedded Relate (external OSS by Neo4j, Apache-2.0) loaded
from the pinned priora snapshot bundle and the manufacturing graph fixture, and
scores both arms with the same metrics.
Live mode is opt-in only via the existing OpenAI-compatible / LiteLLM wiring.
"""

from __future__ import annotations

from examples.llm.eval.relate_executor import execute_cypher_on_relate

from .bundles import (
    load_domain_bundles,
    load_lerobot_mujoco_bundle,
    load_lerobot_mujoco_large_bundle,
    load_lerobot_mujoco_large_hard_bundle,
    load_manufacturing_bundle,
)
from .constants import (
    CAVEAT_TEXT,
    COMPARISON_FIXTURES_DIR,
    DIRECT_CYPHER_SYSTEM_PROMPT,
    FIXTURES_DIR,
    INTENT_FIRST_SYSTEM_PROMPT,
    LEROBOT_GOLDENS_PATH,
    LEROBOT_LARGE_GOLD_CHECKS_PATH,
    LEROBOT_LARGE_GOLDENS_PATH,
    LEROBOT_LARGE_HARD_QUESTIONS_PATH,
    LEROBOT_LARGE_QUESTIONS_PATH,
    LEROBOT_QUESTIONS_PATH,
    MANUFACTURING_GRAPH_PATH,
    MANUFACTURING_ONTOLOGY_PATH,
    PRIORA_LARGE_ONTOLOGY_PATH,
    PRIORA_LARGE_SNAPSHOT_DIR,
    PRIORA_ONTOLOGY_PATH,
    PRIORA_SNAPSHOT_DIR,
    RECORDINGS_DIR,
    ROOT,
    TRACK_A_SPLIT_PATH,
    UNSUPPORTED_DENOMINATOR_RULE,
)
from .live import _create_openai_client, run_live_arm
from .models import DomainBundle, EvalQuestion, FairnessMismatchError, RecordingHashMismatchError
from .prompts import (
    _is_empty_output,
    build_direct_cypher_messages,
    build_intent_first_messages,
    extract_cypher_text,
)
from .recordings import default_recording_path, load_and_verify_recording
from .reporting import _kind_badge, _mean, _rate, aggregate_rows, render_markdown_table
from .runner import run_comparison
from .schema import compute_question_set_hash, format_schema_text, sha256_text
from .scoring import (
    entity_set_match,
    exact_exec_match,
    exact_exec_match_with_names,
    score_cypher_output,
    score_intent_output,
)
from .value_linking import make_relate_value_lookup, score_value_linked_intent_output
from .vocabulary import (
    OntologyVocab,
    count_cypher_invented_vocabulary,
    count_intent_invented_vocabulary,
    count_unbound_literals,
    extract_ontology_vocab,
    gold_query_has_order_by,
    intent_has_aggregation,
)

__all__ = [
    "CAVEAT_TEXT",
    "COMPARISON_FIXTURES_DIR",
    "DIRECT_CYPHER_SYSTEM_PROMPT",
    "DomainBundle",
    "EvalQuestion",
    "FIXTURES_DIR",
    "FairnessMismatchError",
    "INTENT_FIRST_SYSTEM_PROMPT",
    "LEROBOT_GOLDENS_PATH",
    "LEROBOT_LARGE_GOLD_CHECKS_PATH",
    "LEROBOT_LARGE_GOLDENS_PATH",
    "LEROBOT_LARGE_HARD_QUESTIONS_PATH",
    "LEROBOT_LARGE_QUESTIONS_PATH",
    "LEROBOT_QUESTIONS_PATH",
    "MANUFACTURING_GRAPH_PATH",
    "MANUFACTURING_ONTOLOGY_PATH",
    "OntologyVocab",
    "PRIORA_LARGE_ONTOLOGY_PATH",
    "PRIORA_LARGE_SNAPSHOT_DIR",
    "PRIORA_ONTOLOGY_PATH",
    "PRIORA_SNAPSHOT_DIR",
    "RECORDINGS_DIR",
    "ROOT",
    "RecordingHashMismatchError",
    "TRACK_A_SPLIT_PATH",
    "UNSUPPORTED_DENOMINATOR_RULE",
    "_create_openai_client",
    "_is_empty_output",
    "_kind_badge",
    "_mean",
    "_rate",
    "aggregate_rows",
    "build_direct_cypher_messages",
    "build_intent_first_messages",
    "compute_question_set_hash",
    "count_cypher_invented_vocabulary",
    "count_intent_invented_vocabulary",
    "count_unbound_literals",
    "default_recording_path",
    "entity_set_match",
    "exact_exec_match",
    "exact_exec_match_with_names",
    "extract_cypher_text",
    "extract_ontology_vocab",
    "execute_cypher_on_relate",
    "format_schema_text",
    "gold_query_has_order_by",
    "intent_has_aggregation",
    "load_and_verify_recording",
    "load_domain_bundles",
    "load_lerobot_mujoco_bundle",
    "load_lerobot_mujoco_large_bundle",
    "load_lerobot_mujoco_large_hard_bundle",
    "load_manufacturing_bundle",
    "make_relate_value_lookup",
    "render_markdown_table",
    "run_comparison",
    "run_live_arm",
    "score_cypher_output",
    "score_intent_output",
    "score_value_linked_intent_output",
    "sha256_text",
]
