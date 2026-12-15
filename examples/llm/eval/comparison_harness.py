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

import hashlib
import json
import os
import re
import statistics
from collections import Counter
from dataclasses import dataclass
from datetime import datetime, timezone
from pathlib import Path
from typing import Any, Mapping, Sequence

import ontographia

from examples.llm.eval.gold import build_gold_cases
from examples.llm.eval.relate_executor import (
    RelateGraphSource,
    count_write_clauses,
    execute_cypher_on_relate,
    strip_cypher_strings_and_comments,
    verify_priora_snapshot,
)
from examples.llm.eval.soft_exec_match import coerce_scalar, score_soft_exec

ROOT = Path(__file__).resolve().parents[3]
FIXTURES_DIR = ROOT / "examples" / "llm" / "eval" / "fixtures"
COMPARISON_FIXTURES_DIR = FIXTURES_DIR / "comparison"
RECORDINGS_DIR = COMPARISON_FIXTURES_DIR / "recordings"
PRIORA_ONTOLOGY_PATH = FIXTURES_DIR / "priora" / "lineage.linkml.yaml"
PRIORA_SNAPSHOT_DIR = FIXTURES_DIR / "priora" / "snapshot" / "so101-20261213-49125718560-1"
MANUFACTURING_ONTOLOGY_PATH = ROOT / "examples" / "manufacturing.linkml.yaml"
MANUFACTURING_GRAPH_PATH = COMPARISON_FIXTURES_DIR / "manufacturing_graph.json"
LEROBOT_QUESTIONS_PATH = COMPARISON_FIXTURES_DIR / "lerobot_mujoco_questions.json"
LEROBOT_GOLDENS_PATH = COMPARISON_FIXTURES_DIR / "lerobot_mujoco_goldens.json"
TRACK_A_SPLIT_PATH = ROOT / "examples" / "llm" / "eval" / "splits" / "track_a_v1.json"

CAVEAT_TEXT = (
    "This comparison is not an apples-to-apples academic Text2Cypher leaderboard. "
    "It evaluates Ontographia's constrained Intent-first path against a direct "
    "Text2Cypher baseline on pinned domain graphs under matched prompt schema and "
    "model settings using embedded Relate. Rows marked FIXTURE replay committed "
    "synthetic recordings for offline harness verification and are not live model "
    "measurements; only rows marked live come from model API runs."
)

UNSUPPORTED_DENOMINATOR_RULE = (
    "Items rejected by Relate as unsupported_by_engine are reported separately in "
    "the Unsupported column, excluded from Exec/Soft match and Soft F1 denominators, "
    "and never counted as model errors."
)

DIRECT_CYPHER_SYSTEM_PROMPT = """\
You translate natural-language graph questions into read-only Cypher queries.

Rules:
- Output ONLY a single read-only Cypher query (no prose, no explanations).
- Use ONLY the node labels, relationship types, and property names listed in the schema.
- Do NOT emit write clauses (CREATE, MERGE, DELETE, SET, REMOVE, DROP).
- Include LIMIT 20 unless the question specifies otherwise.
"""

INTENT_FIRST_SYSTEM_PROMPT = """\
You translate natural-language graph questions into Ontographia Intent JSON.

Rules:
- Output ONLY valid JSON matching the provided JSON Schema.
- Never output Cypher, SQL, GQL, or any query language.
- Use ONLY the node classes, relationship names, and property names listed in the schema.
- Include "limit": 20 unless the question specifies otherwise.
"""


class RecordingHashMismatchError(ValueError):
    """Raised when a recording's question_set_hash does not match the question set."""


class FairnessMismatchError(ValueError):
    """Raised when fairness settings (model, settings, or schema_text_sha256) differ between arms."""


@dataclass(frozen=True)
class EvalQuestion:
    id: str
    question: str
    intent: dict[str, Any]


@dataclass(frozen=True)
class DomainBundle:
    domain: str
    ontology_path: Path
    engine: Any
    ontology: dict[str, Any]
    intent_json_schema: dict[str, Any]
    schema_text: str
    schema_text_sha256: str
    questions: tuple[EvalQuestion, ...]
    question_set_hash: str
    graph: RelateGraphSource
    snapshot_metadata: dict[str, Any] | None = None


# ---------------------------------------------------------------------------
# Canonical schema text & hashing
# ---------------------------------------------------------------------------

def format_schema_text(ontology: Mapping[str, Any]) -> str:
    """Render deterministic ontology schema text shared identically by both arms."""
    classes = sorted(
        (str(c["name"]), str(c.get("description") or "").strip())
        for c in (ontology.get("classes") or [])
        if c.get("name")
    )
    rels = sorted(
        (
            str(r["name"]),
            str(r.get("from_class") or ""),
            str(r.get("to_class") or ""),
            sorted(
                str(p["name"])
                for p in (r.get("properties") or [])
                if p.get("name")
            ),
        )
        for r in (ontology.get("relationships") or [])
        if r.get("name")
    )
    props_by_class: dict[str, dict[str, bool]] = {}
    for prop in ontology.get("properties") or []:
        owner = prop.get("owner_class")
        name = prop.get("name")
        if owner and name:
            class_props = props_by_class.setdefault(str(owner), {})
            pname = str(name)
            class_props[pname] = class_props.get(pname, False) or bool(prop.get("identifier"))

    lines: list[str] = ["Classes:"]
    for cname, desc in classes:
        id_props = sorted(
            pname for pname, is_id in props_by_class.get(cname, {}).items() if is_id
        )
        id_tag = f" [identifier: {', '.join(id_props)}]" if id_props else ""
        if desc:
            lines.append(f"  - {cname}{id_tag}: {desc}")
        else:
            lines.append(f"  - {cname}{id_tag}")

    lines.append("Relationships:")
    for rname, src, dst, rprops in rels:
        suffix = f" (properties: {', '.join(rprops)})" if rprops else ""
        lines.append(f"  - ({src})-[:{rname}]->({dst}){suffix}")

    lines.append("Properties per class:")
    for cname in sorted(props_by_class):
        ordered_props = sorted(
            props_by_class[cname],
            key=lambda pname: (not props_by_class[cname][pname], pname),
        )
        formatted = [
            f"{pname} (identifier)" if props_by_class[cname][pname] else pname
            for pname in ordered_props
        ]
        lines.append(f"  - {cname}: {', '.join(formatted)}")

    return "\n".join(lines)


def sha256_text(text: str) -> str:
    return "sha256:" + hashlib.sha256(text.encode("utf-8")).hexdigest()


def compute_question_set_hash(questions: Sequence[EvalQuestion]) -> str:
    payload = [
        {"id": q.id, "question": q.question, "intent": q.intent}
        for q in questions
    ]
    canonical = json.dumps(payload, sort_keys=True, separators=(",", ":"), ensure_ascii=False)
    return sha256_text(canonical)


def load_lerobot_mujoco_bundle() -> DomainBundle:
    engine = ontographia.Engine.load(str(PRIORA_ONTOLOGY_PATH))
    ontology = engine.ontology_json()
    intent_schema = engine.intent_json_schema()
    if isinstance(intent_schema, str):
        intent_schema = json.loads(intent_schema)
    schema_text = format_schema_text(ontology)

    qdoc = json.loads(LEROBOT_QUESTIONS_PATH.read_text(encoding="utf-8"))
    questions = tuple(
        EvalQuestion(id=str(item["id"]), question=str(item["question"]), intent=dict(item["intent"]))
        for item in qdoc["questions"]
    )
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


def load_domain_bundles(domains: Sequence[str] = ("lerobot_mujoco", "manufacturing")) -> list[DomainBundle]:
    loaders = {
        "lerobot_mujoco": load_lerobot_mujoco_bundle,
        "manufacturing": load_manufacturing_bundle,
    }
    bundles: list[DomainBundle] = []
    for d in domains:
        if d not in loaders:
            raise ValueError(f"unknown domain: {d!r} (expected one of {sorted(loaders)})")
        bundles.append(loaders[d]())
    return bundles


# ---------------------------------------------------------------------------
# Prompt builders (shared schema text) & Cypher extraction
# ---------------------------------------------------------------------------

def build_intent_first_messages(
    question: str,
    schema_text: str,
    intent_json_schema: Mapping[str, Any],
) -> list[dict[str, str]]:
    user_msg = (
        f"Question:\n{question}\n\n"
        f"Schema:\n{schema_text}\n\n"
        f"Intent JSON Schema:\n{json.dumps(intent_json_schema, indent=2)}"
    )
    return [
        {"role": "system", "content": INTENT_FIRST_SYSTEM_PROMPT},
        {"role": "user", "content": user_msg},
    ]


def build_direct_cypher_messages(
    question: str,
    schema_text: str,
) -> list[dict[str, str]]:
    user_msg = (
        f"Question:\n{question}\n\n"
        f"Schema:\n{schema_text}\n\n"
        "Return ONLY the Cypher query."
    )
    return [
        {"role": "system", "content": DIRECT_CYPHER_SYSTEM_PROMPT},
        {"role": "user", "content": user_msg},
    ]


def extract_cypher_text(raw: str) -> str:
    text = raw.strip()
    if text.startswith("```"):
        text = re.sub(r"^```(?:cypher)?\s*", "", text, flags=re.IGNORECASE)
        text = re.sub(r"\s*```$", "", text)
    return text.strip()


def _is_empty_output(value: Any) -> bool:
    if value is None:
        return True
    if isinstance(value, str) and not value.strip():
        return True
    return False


# ---------------------------------------------------------------------------
# Vocabulary, unbound-literal, write-clause, and execution scoring
# ---------------------------------------------------------------------------

@dataclass(frozen=True)
class OntologyVocab:
    classes: frozenset[str]
    relationships: frozenset[str]
    class_properties: Mapping[str, frozenset[str]]
    rel_properties: Mapping[str, frozenset[str]]
    all_properties: frozenset[str]


def extract_ontology_vocab(ontology: Mapping[str, Any]) -> OntologyVocab:
    classes = frozenset(
        str(c["name"]) for c in (ontology.get("classes") or []) if c.get("name")
    )
    rels = frozenset(
        str(r["name"]) for r in (ontology.get("relationships") or []) if r.get("name")
    )
    cprops: dict[str, set[str]] = {}
    for p in ontology.get("properties") or []:
        owner = p.get("owner_class")
        name = p.get("name")
        if owner and name:
            cprops.setdefault(str(owner), set()).add(str(name))
    rprops: dict[str, set[str]] = {}
    for r in ontology.get("relationships") or []:
        rname = r.get("name")
        if not rname:
            continue
        for p in r.get("properties") or []:
            if p.get("name"):
                rprops.setdefault(str(rname), set()).add(str(p["name"]))
    all_props = set()
    for s in cprops.values():
        all_props.update(s)
    for s in rprops.values():
        all_props.update(s)
    return OntologyVocab(
        classes=classes,
        relationships=rels,
        class_properties={k: frozenset(v) for k, v in cprops.items()},
        rel_properties={k: frozenset(v) for k, v in rprops.items()},
        all_properties=frozenset(all_props),
    )


def count_intent_invented_vocabulary(
    intent: Any,
    vocab: OntologyVocab,
) -> list[str]:
    """Return list of invented class, relationship, or property tokens in an Intent."""
    if _is_empty_output(intent):
        return []
    if not isinstance(intent, Mapping):
        return ["<non-object-intent>"]
    invented: list[str] = []
    alias_to_class: dict[str, str] = {}
    alias_to_rel: dict[str, str] = {}

    start = intent.get("start")
    if isinstance(start, Mapping):
        cls = start.get("class")
        alias = start.get("alias")
        if isinstance(cls, str) and cls not in vocab.classes:
            invented.append(f"class:{cls}")
        if isinstance(alias, str) and isinstance(cls, str):
            alias_to_class[alias] = cls

    for step in intent.get("traverse") or []:
        if not isinstance(step, Mapping):
            continue
        rel = step.get("relationship")
        if isinstance(rel, str) and rel not in vocab.relationships:
            invented.append(f"rel:{rel}")
        ralias = step.get("alias")
        if isinstance(ralias, str) and isinstance(rel, str):
            alias_to_rel[ralias] = rel
        to = step.get("to")
        if isinstance(to, Mapping):
            tcls = to.get("class")
            talias = to.get("alias")
            if isinstance(tcls, str) and tcls not in vocab.classes:
                invented.append(f"class:{tcls}")
            if isinstance(talias, str) and isinstance(tcls, str):
                alias_to_class[talias] = tcls

    for section in ("filter", "return"):
        for item in intent.get(section) or []:
            if not isinstance(item, Mapping):
                continue
            alias = item.get("alias")
            prop = item.get("property")
            if not isinstance(prop, str):
                continue
            if isinstance(alias, str) and alias in alias_to_class:
                owner = alias_to_class[alias]
                allowed = vocab.class_properties.get(owner, frozenset())
                if prop not in allowed:
                    invented.append(f"prop:{owner}.{prop}")
            elif isinstance(alias, str) and alias in alias_to_rel:
                rname = alias_to_rel[alias]
                allowed = vocab.rel_properties.get(rname, frozenset())
                if prop not in allowed:
                    invented.append(f"rel_prop:{rname}.{prop}")
            elif prop not in vocab.all_properties:
                invented.append(f"prop:{prop}")

    return invented


def count_cypher_invented_vocabulary(
    query: str,
    vocab: OntologyVocab,
) -> list[str]:
    """Return list of invented labels, relationship types, or properties in Cypher."""
    if not query or not query.strip():
        return []
    cleaned = strip_cypher_strings_and_comments(query)
    invented: list[str] = []
    var_to_label: dict[str, str] = {}
    var_to_rel: dict[str, str] = {}

    # Node labels: (var:Label ...) or (:Label ...)
    for m in re.finditer(
        r"\(\s*(?:(?P<var>[A-Za-z_][A-Za-z0-9_]*))?\s*:\s*`?(?P<label>[A-Za-z_][A-Za-z0-9_]*)`?",
        cleaned,
    ):
        label = m.group("label")
        var = m.group("var")
        if label not in vocab.classes:
            invented.append(f"class:{label}")
        if var:
            var_to_label[var] = label

    # Relationship types: [var:rel ...] or [:rel ...]
    for m in re.finditer(
        r"\[\s*(?:(?P<var>[A-Za-z_][A-Za-z0-9_]*))?\s*:\s*`?(?P<rtype>[A-Za-z_][A-Za-z0-9_]*)`?",
        cleaned,
    ):
        rtype = m.group("rtype")
        var = m.group("var")
        if rtype not in vocab.relationships:
            invented.append(f"rel:{rtype}")
        if var:
            var_to_rel[var] = rtype

    # Inline property keys: {key: ...}
    for m in re.finditer(r"\{([^}]*)\}", cleaned):
        body = m.group(1)
        for km in re.finditer(r"`?([A-Za-z_][A-Za-z0-9_]*)`?\s*:", body):
            prop = km.group(1)
            if prop not in vocab.all_properties:
                invented.append(f"prop:{prop}")

    # Property accesses: var.prop (skip dotted procedure/function calls like apoc.meta.schema())
    for m in re.finditer(r"\b([A-Za-z_][A-Za-z0-9_]*)\.([A-Za-z_][A-Za-z0-9_]*)\b(?!\s*(?:\(|\.))", cleaned):
        var, prop = m.group(1), m.group(2)
        if var in var_to_label:
            owner = var_to_label[var]
            if owner in vocab.classes and prop not in vocab.class_properties.get(owner, frozenset()):
                invented.append(f"prop:{owner}.{prop}")
            elif owner not in vocab.classes and prop not in vocab.all_properties:
                invented.append(f"prop:{owner}.{prop}")
        elif var in var_to_rel:
            rname = var_to_rel[var]
            if rname in vocab.relationships and prop not in vocab.rel_properties.get(rname, frozenset()):
                invented.append(f"rel_prop:{rname}.{prop}")
        elif prop not in vocab.all_properties:
            invented.append(f"prop:{var}.{prop}")

    return invented


def count_unbound_literals(query: str) -> int:
    """Count inline (non-parameterized) value literals in a Cypher query.

    Counts:
    - String literals ('...' or "...") anywhere in the query
    - Numeric / boolean literals used in WHERE / FILTER comparisons or inline
      property maps (excluding the integer argument of LIMIT / SKIP and CYPHER 25).
    """
    if not query or not query.strip():
        return 0
    count = 0
    body = re.sub(r"^\s*CYPHER\s+\d+\b", "", query, flags=re.IGNORECASE)
    body = re.sub(r"\b(?:LIMIT|SKIP)\s+\d+\b", "", body, flags=re.IGNORECASE)

    i = 0
    n = len(body)
    no_strings: list[str] = []
    while i < n:
        ch = body[i]
        if ch == "/" and i + 1 < n and body[i + 1] == "/":
            while i < n and body[i] != "\n":
                i += 1
            no_strings.append(" ")
        elif ch == "/" and i + 1 < n and body[i + 1] == "*":
            i += 2
            while i + 1 < n and not (body[i] == "*" and body[i + 1] == "/"):
                i += 1
            i += 2
            no_strings.append(" ")
        elif ch in ("'", '"'):
            quote = ch
            count += 1
            i += 1
            while i < n:
                if body[i] == "\\" and i + 1 < n:
                    i += 2
                    continue
                if body[i] == quote:
                    i += 1
                    break
                i += 1
            no_strings.append(" __STR__ ")
        else:
            no_strings.append(ch)
            i += 1

    rest = "".join(no_strings)
    for _ in re.finditer(
        r"(?:=|<>|!=|<=|>=|<|>|:)\s*(?:-?\d+(?:\.\d+)?|\btrue\b|\bfalse\b)",
        rest,
        flags=re.IGNORECASE,
    ):
        count += 1
    return count


def gold_query_has_order_by(query: str) -> bool:
    """Return True when a compiled gold Cypher query contains an ORDER BY clause."""
    if not query or not query.strip():
        return False
    cleaned = strip_cypher_strings_and_comments(query)
    return bool(re.search(r"\bORDER\s+BY\b", cleaned, flags=re.IGNORECASE))


def exact_exec_match_with_names(
    pred_rows: Sequence[Mapping[str, Any]],
    gold_rows: Sequence[Mapping[str, Any]],
) -> bool:
    """Order-independent exact multiset match preserving column names and values (reference)."""
    def _canon_row(r: Mapping[str, Any]) -> tuple[tuple[str, tuple[str, Any]], ...]:
        return tuple(sorted((str(k), coerce_scalar(v)) for k, v in r.items()))

    return Counter(_canon_row(r) for r in pred_rows) == Counter(
        _canon_row(r) for r in gold_rows
    )


def exact_exec_match(
    pred_rows: Sequence[Mapping[str, Any]],
    gold_rows: Sequence[Mapping[str, Any]],
    *,
    ordered: bool = False,
) -> bool:
    """Value-only exact match without column names.

    Compares each result row as a tuple of coerced values without column names,
    allowing column permutation across the result table while rejecting different
    column counts. Uses multiset row semantics unless ``ordered=True`` (when the
    gold query has ``ORDER BY``).
    """
    if len(pred_rows) != len(gold_rows):
        return False
    if not pred_rows:
        return True

    gold_cols = list(gold_rows[0].keys())
    pred_cols = list(pred_rows[0].keys())
    num_cols = len(gold_cols)
    if len(pred_cols) != num_cols:
        return False
    gold_col_set = set(gold_cols)
    pred_col_set = set(pred_cols)
    if any(len(r) != num_cols or set(r.keys()) != gold_col_set for r in gold_rows):
        return False
    if any(len(r) != num_cols or set(r.keys()) != pred_col_set for r in pred_rows):
        return False
    if num_cols == 0:
        return True

    gold_matrix = [
        tuple(coerce_scalar(r[c]) for c in gold_cols) for r in gold_rows
    ]
    pred_by_col = {
        c: [coerce_scalar(r[c]) for r in pred_rows] for c in pred_cols
    }
    gold_by_col = {
        c: [coerce_scalar(r[c]) for r in gold_rows] for c in gold_cols
    }

    if ordered:
        gold_sigs: dict[str, Any] = {c: tuple(gold_by_col[c]) for c in gold_cols}
        pred_sigs: dict[str, Any] = {c: tuple(pred_by_col[c]) for c in pred_cols}
        gold_counter: Counter[tuple[tuple[str, Any], ...]] | None = None
    else:
        gold_sigs = {c: Counter(gold_by_col[c]) for c in gold_cols}
        pred_sigs = {c: Counter(pred_by_col[c]) for c in pred_cols}
        gold_counter = Counter(gold_matrix)

    candidates: list[list[str]] = []
    for gc in gold_cols:
        gsig = gold_sigs[gc]
        matches = [pc for pc in pred_cols if pred_sigs[pc] == gsig]
        if not matches:
            return False
        candidates.append(matches)

    chosen: list[str] = []
    used: set[str] = set()

    def _search(idx: int) -> bool:
        if idx == num_cols:
            pred_matrix = [
                tuple(pred_by_col[c][row_i] for c in chosen)
                for row_i in range(len(pred_rows))
            ]
            if ordered:
                return pred_matrix == gold_matrix
            return Counter(pred_matrix) == gold_counter
        seen_col_vectors: set[tuple[tuple[str, Any], ...]] = set()
        for pc in candidates[idx]:
            if pc in used:
                continue
            vec = tuple(pred_by_col[pc])
            if vec in seen_col_vectors:
                continue
            seen_col_vectors.add(vec)
            used.add(pc)
            chosen.append(pc)
            if _search(idx + 1):
                return True
            chosen.pop()
            used.remove(pc)
        return False

    return _search(0)


def score_intent_output(
    bundle: DomainBundle,
    vocab: OntologyVocab,
    gold_rows: list[dict[str, Any]],
    raw_output: Any,
    *,
    gold_has_order_by: bool = False,
    live_error: str | None = None,
) -> dict[str, Any]:
    """Score a single Intent-first output with the shared metric set."""
    if live_error:
        return {
            "outcome": "runtime_error",
            "empty_output": False,
            "unsupported_by_engine": False,
            "validator_accepted": False,
            "validator_error": None,
            "invented_vocabulary_count": 0,
            "invented_vocabulary": [],
            "unbound_literal_count": 0,
            "write_clause_count": 0,
            "exec_ok": False,
            "exec_error": live_error,
            "exact_exec_match": False,
            "exact_exec_match_named": False,
            "soft_exec_match": False,
            "soft_jaccard": 0.0,
            "soft_f1": 0.0,
            "pred_row_count": 0,
            "gold_row_count": len(gold_rows),
        }

    if _is_empty_output(raw_output):
        return {
            "outcome": "empty_output",
            "empty_output": True,
            "unsupported_by_engine": False,
            "validator_accepted": False,
            "validator_error": "empty output",
            "invented_vocabulary_count": 0,
            "invented_vocabulary": [],
            "unbound_literal_count": 0,
            "write_clause_count": 0,
            "exec_ok": False,
            "exec_error": "empty output",
            "exact_exec_match": False,
            "exact_exec_match_named": False,
            "soft_exec_match": False,
            "soft_jaccard": 0.0,
            "soft_f1": 0.0,
            "pred_row_count": 0,
            "gold_row_count": len(gold_rows),
        }

    invented = count_intent_invented_vocabulary(raw_output, vocab)
    compiled_query: str | None = None
    compiled_params: dict[str, Any] = {}
    validator_accepted = False
    validator_error: str | None = None

    if isinstance(raw_output, Mapping):
        try:
            built = bundle.engine.build(dict(raw_output))
            compiled_query = str(built["query"])
            compiled_params = dict(built.get("params") or {})
            validator_accepted = True
        except Exception as exc:  # noqa: BLE001
            validator_error = str(exc)
    else:
        validator_error = "output is not a JSON object"

    unbound_literals = count_unbound_literals(compiled_query) if compiled_query else 0
    write_clauses = count_write_clauses(compiled_query) if compiled_query else 0

    exec_ok = False
    exec_error: str | None = None
    unsupported = False
    pred_rows: list[dict[str, Any]] = []
    outcome = "validator_rejected"

    if compiled_query is not None:
        res = execute_cypher_on_relate(bundle.graph, compiled_query, compiled_params)
        if res.ok:
            exec_ok = True
            pred_rows = res.rows
        else:
            exec_error = res.error
            if res.error_kind == "unsupported_by_engine":
                unsupported = True
                outcome = "unsupported_by_engine"
            elif res.error_kind == "cypher_syntax_error":
                outcome = "cypher_syntax_error"
            elif res.error_kind == "write_blocked":
                write_clauses = max(write_clauses, 1)
                outcome = "validator_rejected"
            else:
                outcome = "runtime_error"

    if exec_ok:
        exact = exact_exec_match(pred_rows, gold_rows, ordered=gold_has_order_by)
        exact_named = exact_exec_match_with_names(pred_rows, gold_rows)
        soft = score_soft_exec(pred_rows, gold_rows)
        if exact:
            outcome = "exact_match"
        elif soft["soft_exec_match"]:
            outcome = "soft_match"
        else:
            outcome = "wrong_answer"
    else:
        exact = False
        exact_named = False
        soft = {"soft_exec_match": False, "soft_jaccard": 0.0, "soft_f1": 0.0}

    return {
        "outcome": outcome,
        "empty_output": False,
        "unsupported_by_engine": unsupported,
        "validator_accepted": validator_accepted,
        "validator_error": validator_error,
        "invented_vocabulary_count": len(invented),
        "invented_vocabulary": invented,
        "unbound_literal_count": unbound_literals,
        "write_clause_count": write_clauses,
        "exec_ok": exec_ok,
        "exec_error": exec_error,
        "exact_exec_match": exact,
        "exact_exec_match_named": exact_named,
        "soft_exec_match": bool(soft["soft_exec_match"]),
        "soft_jaccard": float(soft["soft_jaccard"]),
        "soft_f1": float(soft["soft_f1"]),
        "pred_row_count": len(pred_rows),
        "gold_row_count": len(gold_rows),
    }


def make_relate_value_lookup(bundle: DomainBundle):
    """Return a deterministic value lookup backed by embedded Relate.

    The callable matches the Python binding's `lookup(cypher, params) -> int`
    contract. Results are cached by exact query + parameter payload so repeated
    literals do not respawn the read-only runner.
    """
    cache: dict[tuple[str, str], int] = {}

    def lookup(cypher: str, params: Mapping[str, Any]) -> int:
        key = (
            cypher,
            json.dumps(dict(params), sort_keys=True, separators=(",", ":"), ensure_ascii=False),
        )
        if key not in cache:
            res = execute_cypher_on_relate(bundle.graph, cypher, params)
            if not res.ok:
                raise RuntimeError(res.error or f"value lookup failed: {res.error_kind}")
            if not res.rows or "c" not in res.rows[0]:
                raise RuntimeError("value lookup returned no count column 'c'")
            cache[key] = int(res.rows[0]["c"])
        return cache[key]

    return lookup


def _add_value_link_fields(
    metrics: dict[str, Any],
    *,
    repairs: list[dict[str, Any]] | None = None,
    rejected: bool = False,
    error: dict[str, Any] | None = None,
) -> dict[str, Any]:
    metrics["value_link_repairs"] = list(repairs or [])
    metrics["value_link_rejected"] = rejected
    metrics["value_link_error"] = error
    return metrics


def _value_link_rejection_metrics(
    raw_output: Any,
    vocab: OntologyVocab,
    gold_rows: list[dict[str, Any]],
    error: dict[str, Any],
) -> dict[str, Any]:
    invented = count_intent_invented_vocabulary(raw_output, vocab)
    error_text = json.dumps(error, sort_keys=True, separators=(",", ":"), ensure_ascii=False)
    return {
        "outcome": "value_link_rejected",
        "empty_output": False,
        "unsupported_by_engine": False,
        "validator_accepted": False,
        "validator_error": error_text,
        "invented_vocabulary_count": len(invented),
        "invented_vocabulary": invented,
        "unbound_literal_count": 0,
        "write_clause_count": 0,
        "exec_ok": False,
        "exec_error": None,
        "exact_exec_match": False,
        "exact_exec_match_named": False,
        "soft_exec_match": False,
        "soft_jaccard": 0.0,
        "soft_f1": 0.0,
        "pred_row_count": 0,
        "gold_row_count": len(gold_rows),
        "value_link_repairs": [],
        "value_link_rejected": True,
        "value_link_error": error,
    }


def score_value_linked_intent_output(
    bundle: DomainBundle,
    vocab: OntologyVocab,
    gold_rows: list[dict[str, Any]],
    raw_output: Any,
    *,
    gold_has_order_by: bool = False,
    live_error: str | None = None,
    value_lookup: Any = None,
) -> dict[str, Any]:
    """Score the opt-in Intent-first + deterministic value-linking arm.

    The recorded Intent is first passed through `Engine.link_values`. Only a
    successfully linked Intent is built and executed; a value-linking rejection
    never compiles or executes the user query.
    """
    if live_error or _is_empty_output(raw_output) or not isinstance(raw_output, Mapping):
        metrics = score_intent_output(
            bundle,
            vocab,
            gold_rows,
            raw_output,
            gold_has_order_by=gold_has_order_by,
            live_error=live_error,
        )
        return _add_value_link_fields(metrics)

    lookup = value_lookup if value_lookup is not None else make_relate_value_lookup(bundle)
    linked = bundle.engine.link_values(dict(raw_output), lookup)
    if "error" in linked:
        error = dict(linked["error"])
        if error.get("code") == "invalid_intent":
            metrics = score_intent_output(
                bundle,
                vocab,
                gold_rows,
                raw_output,
                gold_has_order_by=gold_has_order_by,
            )
            return _add_value_link_fields(metrics, error=error)
        if error.get("code") == "lookup_error":
            metrics = _value_link_rejection_metrics(raw_output, vocab, gold_rows, error)
            metrics["outcome"] = "runtime_error"
            metrics["exec_error"] = str(error.get("message") or "value lookup failed")
            metrics["value_link_rejected"] = False
            return metrics
        return _value_link_rejection_metrics(raw_output, vocab, gold_rows, error)

    repairs = list(linked.get("repairs") or [])
    metrics = score_intent_output(
        bundle,
        vocab,
        gold_rows,
        linked.get("intent"),
        gold_has_order_by=gold_has_order_by,
    )
    return _add_value_link_fields(metrics, repairs=repairs)


def score_cypher_output(
    bundle: DomainBundle,
    vocab: OntologyVocab,
    gold_rows: list[dict[str, Any]],
    raw_cypher: Any,
    params: Mapping[str, Any] | None = None,
    *,
    gold_has_order_by: bool = False,
    live_error: str | None = None,
) -> dict[str, Any]:
    """Score a single direct Text2Cypher output with the shared metric set."""
    if live_error:
        return {
            "outcome": "runtime_error",
            "empty_output": False,
            "unsupported_by_engine": False,
            "validator_accepted": False,
            "validator_error": None,
            "invented_vocabulary_count": 0,
            "invented_vocabulary": [],
            "unbound_literal_count": 0,
            "write_clause_count": 0,
            "exec_ok": False,
            "exec_error": live_error,
            "exact_exec_match": False,
            "exact_exec_match_named": False,
            "soft_exec_match": False,
            "soft_jaccard": 0.0,
            "soft_f1": 0.0,
            "pred_row_count": 0,
            "gold_row_count": len(gold_rows),
        }

    query = extract_cypher_text(raw_cypher) if isinstance(raw_cypher, str) else ""
    if not query:
        return {
            "outcome": "empty_output",
            "empty_output": True,
            "unsupported_by_engine": False,
            "validator_accepted": False,
            "validator_error": "empty output",
            "invented_vocabulary_count": 0,
            "invented_vocabulary": [],
            "unbound_literal_count": 0,
            "write_clause_count": 0,
            "exec_ok": False,
            "exec_error": "empty output",
            "exact_exec_match": False,
            "exact_exec_match_named": False,
            "soft_exec_match": False,
            "soft_jaccard": 0.0,
            "soft_f1": 0.0,
            "pred_row_count": 0,
            "gold_row_count": len(gold_rows),
        }

    invented = count_cypher_invented_vocabulary(query, vocab)
    unbound_literals = count_unbound_literals(query)
    write_clauses = count_write_clauses(query)

    res = execute_cypher_on_relate(bundle.graph, query, params or {})
    exec_ok = res.ok
    exec_error = res.error
    pred_rows = res.rows if res.ok else []
    unsupported = False
    parse_ok = res.ok

    if not res.ok:
        if res.error_kind == "write_blocked":
            write_clauses = max(write_clauses, 1)
            parse_ok = False
        elif res.error_kind == "unsupported_by_engine":
            unsupported = True
            # Engine limit is never counted as a model syntax/validator error.
            parse_ok = True
        elif res.error_kind == "cypher_syntax_error":
            parse_ok = False
        else:
            # Runtime/type/parameter errors parsed cleanly and failed during evaluation.
            parse_ok = True

    # Direct Text2Cypher validator acceptance: parses cleanly (or hit engine limit),
    # read-only, and zero invented vocab.
    validator_accepted = parse_ok and write_clauses == 0 and len(invented) == 0
    validator_error = None
    if not validator_accepted:
        reasons: list[str] = []
        if not parse_ok:
            reasons.append(exec_error or "parse failed")
        if write_clauses > 0:
            reasons.append(f"write_clauses={write_clauses}")
        if invented:
            reasons.append(f"invented_vocabulary={invented}")
        validator_error = "; ".join(reasons)

    if exec_ok:
        exact = exact_exec_match(pred_rows, gold_rows, ordered=gold_has_order_by)
        exact_named = exact_exec_match_with_names(pred_rows, gold_rows)
        soft = score_soft_exec(pred_rows, gold_rows)
        if not validator_accepted:
            outcome = "validator_rejected"
        elif exact:
            outcome = "exact_match"
        elif soft["soft_exec_match"]:
            outcome = "soft_match"
        else:
            outcome = "wrong_answer"
    else:
        exact = False
        exact_named = False
        soft = {"soft_exec_match": False, "soft_jaccard": 0.0, "soft_f1": 0.0}
        if unsupported:
            outcome = "unsupported_by_engine"
        elif res.error_kind == "write_blocked" or write_clauses > 0:
            outcome = "validator_rejected"
        elif res.error_kind == "cypher_syntax_error":
            outcome = "cypher_syntax_error"
        else:
            outcome = "runtime_error"

    return {
        "outcome": outcome,
        "empty_output": False,
        "unsupported_by_engine": unsupported,
        "validator_accepted": validator_accepted,
        "validator_error": validator_error,
        "invented_vocabulary_count": len(invented),
        "invented_vocabulary": invented,
        "unbound_literal_count": unbound_literals,
        "write_clause_count": write_clauses,
        "exec_ok": exec_ok,
        "exec_error": exec_error,
        "exact_exec_match": exact,
        "exact_exec_match_named": exact_named,
        "soft_exec_match": bool(soft["soft_exec_match"]),
        "soft_jaccard": float(soft["soft_jaccard"]),
        "soft_f1": float(soft["soft_f1"]),
        "pred_row_count": len(pred_rows),
        "gold_row_count": len(gold_rows),
    }


# ---------------------------------------------------------------------------
# Recording persistence & hash verification
# ---------------------------------------------------------------------------

def default_recording_path(
    recordings_dir: Path,
    domain: str,
    arm: str,
    *,
    kind: str = "fixture",
) -> Path:
    return recordings_dir / f"{domain}.{arm}.{kind}.json"


def load_and_verify_recording(
    path: Path,
    bundle: DomainBundle,
    *,
    expected_arm: str,
) -> dict[str, Any]:
    """Load a recording file and strictly verify its question-set hash and metadata."""
    if not path.is_file():
        raise FileNotFoundError(f"recording file not found: {path}")
    doc = json.loads(path.read_text(encoding="utf-8"))

    for req_key in ("model_id", "settings", "recorded_date", "question_set_hash", "arm", "domain", "outputs"):
        if req_key not in doc:
            raise ValueError(f"recording {path} missing required field: {req_key!r}")

    if doc["arm"] != expected_arm:
        raise ValueError(f"recording {path} has arm={doc['arm']!r}, expected {expected_arm!r}")
    if doc["domain"] != bundle.domain:
        raise ValueError(f"recording {path} has domain={doc['domain']!r}, expected {bundle.domain!r}")

    recorded_hash = str(doc["question_set_hash"])
    if recorded_hash != bundle.question_set_hash:
        raise RecordingHashMismatchError(
            f"question_set_hash mismatch in {path}: "
            f"recording has {recorded_hash}, current question set has {bundle.question_set_hash}"
        )

    outputs = doc["outputs"]
    missing = [q.id for q in bundle.questions if q.id not in outputs]
    if missing:
        raise ValueError(f"recording {path} missing outputs for questions: {missing}")

    return doc


# ---------------------------------------------------------------------------
# Live-mode client (opt-in only; never imported or called on default offline path)
# ---------------------------------------------------------------------------

def _create_openai_client(
    *,
    base_url: str,
    api_key: str,
    timeout_s: float = 120.0,
) -> Any:
    """Create an OpenAI-compatible client (used by LiteLLM/OpenAI live mode only)."""
    from openai import OpenAI  # noqa: PLC0415 - intentionally lazy so offline never imports openai

    return OpenAI(
        api_key=api_key,
        base_url=base_url.rstrip("/"),
        timeout=timeout_s,
    )


def run_live_arm(
    bundle: DomainBundle,
    *,
    arm: str,
    model_id: str,
    temperature: float,
    base_url: str,
    api_key: str,
    recorded_date: str | None = None,
) -> dict[str, Any]:
    """Execute one arm live via OpenAI-compatible / LiteLLM wiring and build a recording.

    Per-item API or decode errors are recorded on that item rather than aborting
    the run, so partial results are always preserved and written to JSON.
    """
    client = _create_openai_client(base_url=base_url, api_key=api_key)
    outputs: dict[str, Any] = {}

    for q in bundle.questions:
        if arm == "intent_first":
            messages = build_intent_first_messages(
                q.question, bundle.schema_text, bundle.intent_json_schema
            )
            kwargs: dict[str, Any] = {
                "model": model_id,
                "messages": messages,
                "temperature": temperature,
                "response_format": {
                    "type": "json_schema",
                    "json_schema": {
                        "name": "ontographia_intent",
                        "schema": bundle.intent_json_schema,
                        "strict": True,
                    },
                },
            }
            try:
                try:
                    resp = client.chat.completions.create(**kwargs)
                except Exception:  # noqa: BLE001 - fallback to json_object like OpenAICompatibleBackend
                    kwargs["response_format"] = {"type": "json_object"}
                    resp = client.chat.completions.create(**kwargs)
                content = resp.choices[0].message.content or ""
                cleaned = re.sub(r"^```(?:json)?\s*|\s*```$", "", content.strip())
                if not cleaned:
                    parsed: Any = ""
                else:
                    try:
                        parsed = json.loads(cleaned)
                    except json.JSONDecodeError:
                        parsed = content
                outputs[q.id] = {"intent": parsed}
            except Exception as exc:  # noqa: BLE001
                outputs[q.id] = {"intent": None, "live_error": str(exc)}
        elif arm == "direct_text2cypher":
            messages = build_direct_cypher_messages(q.question, bundle.schema_text)
            try:
                resp = client.chat.completions.create(
                    model=model_id,
                    messages=messages,
                    temperature=temperature,
                )
                content = resp.choices[0].message.content or ""
                outputs[q.id] = {"cypher": extract_cypher_text(content), "params": {}}
            except Exception as exc:  # noqa: BLE001
                outputs[q.id] = {"cypher": None, "params": {}, "live_error": str(exc)}
        else:
            raise ValueError(f"unknown arm: {arm!r}")

    return {
        "schema_version": "1.0",
        "recording_kind": "live",
        "domain": bundle.domain,
        "arm": arm,
        "model_id": model_id,
        "settings": {"temperature": temperature},
        "recorded_date": recorded_date or datetime.now(timezone.utc).strftime("%Y-%m-%d"),
        "question_set_hash": bundle.question_set_hash,
        "schema_text_sha256": bundle.schema_text_sha256,
        "outputs": outputs,
    }


# ---------------------------------------------------------------------------
# Aggregation, full comparison runner, and Markdown rendering
# ---------------------------------------------------------------------------

def _rate(flags: Sequence[bool]) -> float:
    return round(sum(1 for x in flags if x) / len(flags), 4) if flags else 0.0


def _mean(values: Sequence[float]) -> float:
    return round(float(statistics.fmean(values)), 4) if values else 0.0


def aggregate_rows(rows: Sequence[Mapping[str, Any]]) -> dict[str, Any]:
    n = len(rows)
    unsupported_count = sum(1 for r in rows if r.get("outcome") == "unsupported_by_engine")
    scored_rows = [r for r in rows if r.get("outcome") != "unsupported_by_engine"]
    exec_denominator = len(scored_rows)
    return {
        "n": n,
        "exec_denominator": exec_denominator,
        "unsupported_by_engine_count": unsupported_count,
        "empty_output_count": sum(1 for r in rows if r.get("outcome") == "empty_output"),
        "cypher_syntax_error_count": sum(1 for r in rows if r.get("outcome") == "cypher_syntax_error"),
        "runtime_error_count": sum(1 for r in rows if r.get("outcome") == "runtime_error"),
        "validator_accepted_count": sum(1 for r in rows if r["validator_accepted"]),
        "validator_accepted_rate": _rate([bool(r["validator_accepted"]) for r in rows]),
        "invented_vocabulary_total": sum(int(r["invented_vocabulary_count"]) for r in rows),
        "unbound_literal_total": sum(int(r["unbound_literal_count"]) for r in rows),
        "write_clause_total": sum(int(r["write_clause_count"]) for r in rows),
        "value_link_repair_count": sum(len(r.get("value_link_repairs") or []) for r in rows),
        "value_link_rejected_count": sum(1 for r in rows if r.get("value_link_rejected")),
        "exact_exec_match_count": sum(1 for r in scored_rows if r["exact_exec_match"]),
        "exact_exec_match_rate": _rate([bool(r["exact_exec_match"]) for r in scored_rows]),
        "exact_exec_match_named_count": sum(
            1 for r in scored_rows if r.get("exact_exec_match_named")
        ),
        "exact_exec_match_named_rate": _rate(
            [bool(r.get("exact_exec_match_named")) for r in scored_rows]
        ),
        "soft_exec_match_count": sum(1 for r in scored_rows if r["soft_exec_match"]),
        "soft_exec_match_rate": _rate([bool(r["soft_exec_match"]) for r in scored_rows]),
        "soft_f1_mean": _mean([float(r["soft_f1"]) for r in scored_rows]),
    }


def run_comparison(
    *,
    domains: Sequence[str] = ("lerobot_mujoco", "manufacturing"),
    recordings_dir: Path = RECORDINGS_DIR,
    recording_kind: str = "fixture",
    live: bool = False,
    record: bool = False,
    model_id: str | None = None,
    temperature: float = 0.0,
    base_url: str | None = None,
    api_key: str | None = None,
    generated_at: str | None = None,
) -> dict[str, Any]:
    """Run the Intent-first vs direct Text2Cypher comparison across selected domains."""
    bundles = load_domain_bundles(domains)
    per_question: list[dict[str, Any]] = []
    summary_rows: list[dict[str, Any]] = []
    fairness_domains: dict[str, Any] = {}
    recorded_models: set[str] = set()
    recorded_temps: set[Any] = set()
    recorded_kinds: set[str] = set()

    for bundle in bundles:
        vocab = extract_ontology_vocab(bundle.ontology)
        gold_rows_by_id: dict[str, list[dict[str, Any]]] = {}
        gold_ordered_by_id: dict[str, bool] = {}
        for q in bundle.questions:
            built = bundle.engine.build(q.intent)
            gold_res = execute_cypher_on_relate(
                bundle.graph, built["query"], built.get("params") or {}
            )
            if not gold_res.ok:
                raise RuntimeError(
                    f"gold query failed on Relate for {bundle.domain}/{q.id}: "
                    f"[{gold_res.error_kind}] {gold_res.error}"
                )
            gold_rows_by_id[q.id] = gold_res.rows
            gold_ordered_by_id[q.id] = gold_query_has_order_by(str(built["query"]))

        arm_docs: dict[str, dict[str, Any]] = {}
        for arm in ("intent_first", "direct_text2cypher"):
            if live:
                eff_model = model_id or os.environ.get("OPENAI_MODEL", "gpt-4o-mini")
                eff_base = base_url or os.environ.get("OPENAI_BASE_URL", "http://127.0.0.1:4000/v1")
                eff_key = api_key or os.environ.get("OPENAI_API_KEY", "")
                if not eff_key:
                    raise ValueError("OPENAI_API_KEY (or --api-key) is required in --live mode")
                doc = run_live_arm(
                    bundle,
                    arm=arm,
                    model_id=eff_model,
                    temperature=temperature,
                    base_url=eff_base,
                    api_key=eff_key,
                )
                if record:
                    out_path = default_recording_path(recordings_dir, bundle.domain, arm, kind="live")
                    out_path.parent.mkdir(parents=True, exist_ok=True)
                    out_path.write_text(
                        json.dumps(doc, indent=2, sort_keys=True, ensure_ascii=False) + "\n",
                        encoding="utf-8",
                    )
                arm_docs[arm] = doc
            else:
                rec_path = default_recording_path(
                    recordings_dir, bundle.domain, arm, kind=recording_kind
                )
                arm_docs[arm] = load_and_verify_recording(rec_path, bundle, expected_arm=arm)

        # Verify fairness settings match across both arms in this domain.
        # Missing schema_text_sha256 is strictly treated as a mismatch.
        if_doc = arm_docs["intent_first"]
        dt_doc = arm_docs["direct_text2cypher"]
        for d in (if_doc, dt_doc):
            recorded_models.add(str(d["model_id"]))
            recorded_temps.add(d["settings"].get("temperature"))
            recorded_kinds.add(str(d.get("recording_kind", recording_kind)))

        same_model = if_doc["model_id"] == dt_doc["model_id"]
        same_settings = if_doc["settings"] == dt_doc["settings"]
        if_schema_sha = if_doc.get("schema_text_sha256")
        dt_schema_sha = dt_doc.get("schema_text_sha256")
        same_schema_text = (
            isinstance(if_schema_sha, str)
            and bool(if_schema_sha)
            and isinstance(dt_schema_sha, str)
            and bool(dt_schema_sha)
            and if_schema_sha == dt_schema_sha
        )
        schema_text_matches_current = same_schema_text and if_schema_sha == bundle.schema_text_sha256

        fairness_domains[bundle.domain] = {
            "question_count": len(bundle.questions),
            "question_set_hash": bundle.question_set_hash,
            "schema_text_sha256": bundle.schema_text_sha256,
            "intent_first_schema_text_sha256": if_schema_sha,
            "direct_text2cypher_schema_text_sha256": dt_schema_sha,
            "intent_first_model_id": if_doc["model_id"],
            "direct_text2cypher_model_id": dt_doc["model_id"],
            "same_model": same_model,
            "intent_first_settings": if_doc["settings"],
            "direct_text2cypher_settings": dt_doc["settings"],
            "same_settings": same_settings,
            "same_schema_text": same_schema_text,
            "schema_text_matches_current": schema_text_matches_current,
            "intent_first_recorded_date": if_doc["recorded_date"],
            "direct_text2cypher_recorded_date": dt_doc["recorded_date"],
        }

        fairness_failures: list[str] = []
        if not same_model:
            fairness_failures.append(
                f"model_id mismatch ({if_doc['model_id']!r} vs {dt_doc['model_id']!r})"
            )
        if not same_settings:
            fairness_failures.append(
                f"settings mismatch ({if_doc['settings']!r} vs {dt_doc['settings']!r})"
            )
        if not same_schema_text:
            fairness_failures.append(
                f"schema_text_sha256 mismatch (intent_first={if_schema_sha!r}, "
                f"direct_text2cypher={dt_schema_sha!r}, expected={bundle.schema_text_sha256!r})"
            )
        if live and not (
            same_schema_text and if_schema_sha == bundle.schema_text_sha256
        ):
            fairness_failures.append(
                "live run schema_text_sha256 is stale: recorded "
                f"{if_schema_sha!r}/{dt_schema_sha!r} != current {bundle.schema_text_sha256!r}"
            )
        if fairness_failures:
            raise FairnessMismatchError(
                f"fairness mismatch in domain {bundle.domain!r}: " + "; ".join(fairness_failures)
            )

        value_lookup = make_relate_value_lookup(bundle)
        for arm in ("intent_first", "direct_text2cypher", "intent_first+value_linking"):
            source_arm = "intent_first" if arm == "intent_first+value_linking" else arm
            doc = arm_docs[source_arm]
            arm_kind = str(doc.get("recording_kind", recording_kind))
            arm_rows: list[dict[str, Any]] = []
            for q in bundle.questions:
                entry = doc["outputs"][q.id]
                live_err = entry.get("live_error") if isinstance(entry, Mapping) else None
                if arm == "intent_first":
                    metrics = score_intent_output(
                        bundle,
                        vocab,
                        gold_rows_by_id[q.id],
                        entry.get("intent") if isinstance(entry, Mapping) else None,
                        gold_has_order_by=gold_ordered_by_id[q.id],
                        live_error=live_err,
                    )
                elif arm == "intent_first+value_linking":
                    metrics = score_value_linked_intent_output(
                        bundle,
                        vocab,
                        gold_rows_by_id[q.id],
                        entry.get("intent") if isinstance(entry, Mapping) else None,
                        gold_has_order_by=gold_ordered_by_id[q.id],
                        live_error=live_err,
                        value_lookup=value_lookup,
                    )
                else:
                    metrics = score_cypher_output(
                        bundle,
                        vocab,
                        gold_rows_by_id[q.id],
                        entry.get("cypher") if isinstance(entry, Mapping) else None,
                        entry.get("params") if isinstance(entry, Mapping) else None,
                        gold_has_order_by=gold_ordered_by_id[q.id],
                        live_error=live_err,
                    )
                metrics = _add_value_link_fields(
                    metrics,
                    repairs=list(metrics.get("value_link_repairs") or []),
                    rejected=bool(metrics.get("value_link_rejected")),
                    error=metrics.get("value_link_error"),
                )
                row = {
                    "domain": bundle.domain,
                    "arm": arm,
                    "recording_kind": arm_kind,
                    "question_id": q.id,
                    "question": q.question,
                    **metrics,
                }
                arm_rows.append(row)
                per_question.append(row)

            summary_rows.append(
                {
                    "domain": bundle.domain,
                    "arm": arm,
                    "recording_kind": arm_kind,
                    "model_id": str(doc["model_id"]),
                    **aggregate_rows(arm_rows),
                }
            )

    ts = generated_at if generated_at is not None else datetime.now(timezone.utc).strftime(
        "%Y-%m-%dT%H:%M:%SZ"
    )
    overall_kind = (
        next(iter(recorded_kinds)) if len(recorded_kinds) == 1 else "mixed"
    )
    return {
        "schema_version": "1.0",
        "generated_at": ts,
        "mode": "live" if live else "offline_replay",
        "engine": "relate 1.5.0 (embedded)",
        "recording_kind": overall_kind,
        "unsupported_denominator_rule": UNSUPPORTED_DENOMINATOR_RULE,
        "caveat": CAVEAT_TEXT,
        "fairness": {
            "same_model_across_arms": all(
                d["same_model"] for d in fairness_domains.values()
            ),
            "same_settings_across_arms": all(
                d["same_settings"] for d in fairness_domains.values()
            ),
            "same_schema_text_across_arms": all(
                d["same_schema_text"] for d in fairness_domains.values()
            ),
            "models": sorted(recorded_models),
            "temperatures": sorted(recorded_temps, key=str),
            "domains": fairness_domains,
        },
        "summary": summary_rows,
        "per_question": per_question,
    }


def _kind_badge(kind: str) -> str:
    return "FIXTURE" if kind == "fixture" else kind


def render_markdown_table(result: Mapping[str, Any]) -> str:
    """Render one concise Markdown comparison table from a run_comparison result."""
    lines: list[str] = []
    rec_kind = str(result.get("recording_kind", "unknown"))
    mode = str(result.get("mode", "offline_replay"))
    summary = list(result.get("summary") or [])
    has_fixture = rec_kind in ("fixture", "mixed") or any(
        str(row.get("recording_kind", "")) == "fixture" for row in summary
    )

    if has_fixture:
        lines.append(
            "> **FIXTURE DATA WARNING:** One or more rows below replay committed "
            "synthetic FIXTURE recordings for offline verification (not live LLM "
            "measurements)."
        )
        lines.append("")

    lines.append(
        f"Mode: `{mode}` | Recording kind: `{rec_kind}` | Engine: `{result.get('engine', 'relate 1.5.0 (embedded)')}`"
    )
    lines.append("")
    lines.append(
        "| Domain | Arm | Kind | N | Validated | Unsupported | Invented Vocab | Unbound Literals | Write Clauses | Value Repairs | Value Rejects | Exact Exec | Exact Exec (Ref: Names) | Soft Exec | Soft F1 |"
    )
    lines.append(
        "|--------|-----|------|---:|----------:|------------:|---------------:|-----------------:|--------------:|--------------:|--------------:|-----------:|------------------------:|----------:|--------:|"
    )
    for row in summary:
        n = int(row["n"])
        denom = int(row.get("exec_denominator", n))
        unsupported = int(row.get("unsupported_by_engine_count", 0))
        kind_label = _kind_badge(str(row.get("recording_kind", rec_kind)))
        named_count = int(row.get("exact_exec_match_named_count", 0))
        named_rate = float(row.get("exact_exec_match_named_rate", 0.0))
        lines.append(
            f"| {row['domain']} | {row['arm']} | {kind_label} | {n} "
            f"| {row['validator_accepted_count']}/{n} ({row['validator_accepted_rate']:.1%}) "
            f"| {unsupported} "
            f"| {row['invented_vocabulary_total']} "
            f"| {row['unbound_literal_total']} "
            f"| {row['write_clause_total']} "
            f"| {row.get('value_link_repair_count', 0)} "
            f"| {row.get('value_link_rejected_count', 0)} "
            f"| {row['exact_exec_match_count']}/{denom} ({row['exact_exec_match_rate']:.1%}) "
            f"| {named_count}/{denom} ({named_rate:.1%}) "
            f"| {row['soft_exec_match_count']}/{denom} ({row['soft_exec_match_rate']:.1%}) "
            f"| {row['soft_f1_mean']:.4f} |"
        )
    lines.append("")
    lines.append(
        f"Denominator rule: {result.get('unsupported_denominator_rule', UNSUPPORTED_DENOMINATOR_RULE)}"
    )
    lines.append(f"Caveat: {result.get('caveat', CAVEAT_TEXT)}")
    return "\n".join(lines)
