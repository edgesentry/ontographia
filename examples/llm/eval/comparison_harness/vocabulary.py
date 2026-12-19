from __future__ import annotations

import re
from dataclasses import dataclass
from typing import Any, Mapping

from examples.llm.eval.relate_executor import strip_cypher_strings_and_comments

from .prompts import _is_empty_output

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


def intent_has_aggregation(intent: Mapping[str, Any] | None) -> bool:
    """Return True when any projected item uses an aggregate function."""
    if not isinstance(intent, Mapping):
        return False
    return any(
        isinstance(item, Mapping) and bool(item.get("aggregate"))
        for item in (intent.get("return") or [])
    )


def gold_query_has_order_by(query: str) -> bool:
    """Return True when a compiled gold Cypher query contains an ORDER BY clause."""
    if not query or not query.strip():
        return False
    cleaned = strip_cypher_strings_and_comments(query)
    return bool(re.search(r"\bORDER\s+BY\b", cleaned, flags=re.IGNORECASE))
