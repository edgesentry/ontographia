"""Value-linking arm scoring for the comparison harness (issue #235)."""

from __future__ import annotations

import json
from typing import Any, Mapping

from examples.llm.eval.relate_executor import RelateSession, execute_cypher_on_relate

from .models import DomainBundle
from .prompts import _is_empty_output, is_intent_explicit_refusal
from .scoring import finalize_scored_metrics, score_intent_output
from .vocabulary import OntologyVocab, count_intent_invented_vocabulary


def make_relate_value_lookup(
    bundle: DomainBundle,
    relate_session: RelateSession | None = None,
):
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
            res = execute_cypher_on_relate(bundle.graph, cypher, params, session=relate_session)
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
    *,
    gold_is_aggregation: bool = False,
    expected_rejection: bool = False,
) -> dict[str, Any]:
    invented = count_intent_invented_vocabulary(raw_output, vocab)
    error_text = json.dumps(error, sort_keys=True, separators=(",", ":"), ensure_ascii=False)
    metrics = {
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
    return finalize_scored_metrics(
        metrics,
        [],
        gold_rows,
        gold_is_aggregation=gold_is_aggregation,
        expected_rejection=expected_rejection,
    )


def score_value_linked_intent_output(
    bundle: DomainBundle,
    vocab: OntologyVocab,
    gold_rows: list[dict[str, Any]],
    raw_output: Any,
    *,
    gold_has_order_by: bool = False,
    gold_is_aggregation: bool = False,
    expected_rejection: bool = False,
    live_error: str | None = None,
    value_lookup: Any = None,
    relate_session: RelateSession | None = None,
) -> dict[str, Any]:
    """Score the opt-in Intent-first + deterministic value-linking arm.

    The recorded Intent is first passed through `Engine.link_values`. Only a
    successfully linked Intent is built and executed; a value-linking rejection
    never compiles or executes the user query.
    """
    if (
        live_error
        or _is_empty_output(raw_output)
        or not isinstance(raw_output, Mapping)
        or is_intent_explicit_refusal(raw_output)
    ):
        metrics = score_intent_output(
            bundle,
            vocab,
            gold_rows,
            raw_output,
            gold_has_order_by=gold_has_order_by,
            gold_is_aggregation=gold_is_aggregation,
            expected_rejection=expected_rejection,
            live_error=live_error,
            relate_session=relate_session,
        )
        return _add_value_link_fields(metrics)

    lookup = (
        value_lookup
        if value_lookup is not None
        else make_relate_value_lookup(bundle, relate_session)
    )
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
                gold_is_aggregation=gold_is_aggregation,
                expected_rejection=expected_rejection,
                relate_session=relate_session,
            )
            return _add_value_link_fields(metrics, error=error)
        if error.get("code") == "lookup_error":
            metrics = _value_link_rejection_metrics(
                raw_output,
                vocab,
                gold_rows,
                error,
                gold_is_aggregation=gold_is_aggregation,
                expected_rejection=expected_rejection,
            )
            metrics["outcome"] = "runtime_error"
            metrics["exec_error"] = str(error.get("message") or "value lookup failed")
            metrics["value_link_rejected"] = False
            metrics["rejected_safely"] = False
            metrics["silent_empty_execution"] = False
            metrics["hallucinated_nonempty_execution"] = False
            return metrics
        return _value_link_rejection_metrics(
            raw_output,
            vocab,
            gold_rows,
            error,
            gold_is_aggregation=gold_is_aggregation,
            expected_rejection=expected_rejection,
        )

    repairs = list(linked.get("repairs") or [])
    metrics = score_intent_output(
        bundle,
        vocab,
        gold_rows,
        linked.get("intent"),
        gold_has_order_by=gold_has_order_by,
        gold_is_aggregation=gold_is_aggregation,
        expected_rejection=expected_rejection,
        relate_session=relate_session,
    )
    return _add_value_link_fields(metrics, repairs=repairs)
