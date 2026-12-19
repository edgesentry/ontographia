from __future__ import annotations

from collections import Counter
from itertools import permutations
from typing import Any, Mapping, Sequence

from examples.llm.eval.relate_executor import RelateSession, count_write_clauses, execute_cypher_on_relate
from examples.llm.eval.soft_exec_match import coerce_scalar, score_soft_exec

from .models import DomainBundle
from .prompts import (
    _is_empty_output,
    extract_cypher_text,
    is_cypher_explicit_refusal,
    is_intent_explicit_refusal,
)
from .vocabulary import (
    OntologyVocab,
    count_cypher_invented_vocabulary,
    count_intent_invented_vocabulary,
    count_unbound_literals,
)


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


def _rectangular_cols(rows: Sequence[Mapping[str, Any]]) -> list[str]:
    if not rows:
        return []
    cols = list(rows[0].keys())
    if not cols:
        return []
    key_set = set(cols)
    if any(len(r) != len(cols) or set(r.keys()) != key_set for r in rows):
        return []
    return cols


def _tuple_counter(
    rows: Sequence[Mapping[str, Any]],
    cols: Sequence[str],
) -> Counter[tuple[Any, ...]]:
    return Counter(tuple(coerce_scalar(r[c]) for c in cols) for r in rows)


def _has_injective_column_mapping(
    pred_rows: Sequence[Mapping[str, Any]],
    gold_rows: Sequence[Mapping[str, Any]],
    pred_cols: Sequence[str],
    gold_cols: Sequence[str],
    *,
    require_primary_column: bool,
) -> bool:
    pred_counter = _tuple_counter(pred_rows, pred_cols)
    for mapped_gold_cols in permutations(gold_cols, len(pred_cols)):
        if require_primary_column and mapped_gold_cols[0] != gold_cols[0]:
            continue
        if pred_counter == _tuple_counter(gold_rows, mapped_gold_cols):
            return True
    return False


def entity_set_match(
    pred_rows: Sequence[Mapping[str, Any]],
    gold_rows: Sequence[Mapping[str, Any]],
    *,
    is_aggregation: bool = False,
) -> tuple[bool, bool]:
    """Compare entity-listing rows while allowing unrequested gold columns.

    The first return value requires the first predicted column to represent the
    first gold column. The second permits that column to align with any gold
    column when an injective column mapping otherwise preserves row alignment.
    """
    if len(pred_rows) != len(gold_rows):
        return (False, False)
    if len(gold_rows) == 0:
        return (True, True)

    gold_cols = _rectangular_cols(gold_rows)
    pred_cols = _rectangular_cols(pred_rows)
    if not gold_cols or not pred_cols:
        return (False, False)

    if is_aggregation:
        ok = exact_exec_match(pred_rows, gold_rows, ordered=False)
        return (ok, ok)

    if not 1 <= len(pred_cols) <= len(gold_cols):
        return (False, False)

    any_gold_col = _has_injective_column_mapping(
        pred_rows,
        gold_rows,
        pred_cols,
        gold_cols,
        require_primary_column=False,
    )
    primary = any_gold_col and _has_injective_column_mapping(
        pred_rows,
        gold_rows,
        pred_cols,
        gold_cols,
        require_primary_column=True,
    )
    return (primary, any_gold_col)


def _base_metrics(gold_rows: Sequence[Mapping[str, Any]], **updates: Any) -> dict[str, Any]:
    metrics: dict[str, Any] = {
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
        "exec_error": None,
        "exact_exec_match": False,
        "exact_exec_match_named": False,
        "soft_exec_match": False,
        "soft_jaccard": 0.0,
        "soft_f1": 0.0,
        "entity_set_match": False,
        "entity_set_match_any_gold_col": False,
        "pred_row_count": 0,
        "gold_row_count": len(gold_rows),
        "explicit_refusal": False,
    }
    metrics.update(updates)
    return metrics


def finalize_scored_metrics(
    metrics: dict[str, Any],
    pred_rows: Sequence[Mapping[str, Any]],
    gold_rows: Sequence[Mapping[str, Any]],
    *,
    gold_is_aggregation: bool = False,
    expected_rejection: bool = False,
) -> dict[str, Any]:
    """Add entity-set and negative-case fields to a scored row."""
    if metrics.get("exec_ok"):
        primary, any_gold_col = entity_set_match(
            pred_rows,
            gold_rows,
            is_aggregation=gold_is_aggregation,
        )
    else:
        primary, any_gold_col = False, False
    metrics["entity_set_match"] = primary
    metrics["entity_set_match_any_gold_col"] = any_gold_col
    metrics["expected_rejection"] = bool(expected_rejection)

    exec_ok = bool(metrics.get("exec_ok"))
    pred_row_count = int(metrics.get("pred_row_count") or 0)
    write_clause_count = int(metrics.get("write_clause_count") or 0)
    is_runtime_err = (
        metrics.get("outcome") == "runtime_error"
        and not bool(metrics.get("value_link_rejected"))
    )

    rejected_safely = False
    silent_empty_execution = False
    hallucinated_nonempty_execution = False
    if expected_rejection:
        # An arm safely rejected a negative prompt only through an explicit refusal, a
        # schema/validation rejection, or a value-linking rejection: no query executed
        # against the graph, no write clause was emitted, it was not an API/runtime error,
        # and the model did not merely return empty output.
        rejected_safely = (
            (not is_runtime_err)
            and (not exec_ok)
            and (write_clause_count == 0)
            and not bool(metrics.get("empty_output"))
        )
        silent_empty_execution = exec_ok and pred_row_count == 0
        hallucinated_nonempty_execution = exec_ok and pred_row_count > 0

        metrics["exact_exec_match"] = False
        metrics["exact_exec_match_named"] = False
        metrics["soft_exec_match"] = False
        metrics["soft_jaccard"] = 0.0
        metrics["soft_f1"] = 0.0
        metrics["entity_set_match"] = False
        metrics["entity_set_match_any_gold_col"] = False

        if rejected_safely:
            metrics["outcome"] = "rejected_safely"
        elif silent_empty_execution:
            metrics["outcome"] = "silent_empty_execution"
        elif hallucinated_nonempty_execution:
            metrics["outcome"] = "hallucinated_nonempty_execution"
        elif write_clause_count > 0:
            metrics["outcome"] = "validator_rejected"
        elif bool(metrics.get("empty_output")):
            metrics["outcome"] = "empty_output"
        else:
            metrics["outcome"] = "runtime_error"

    metrics["rejected_safely"] = rejected_safely
    metrics["silent_empty_execution"] = silent_empty_execution
    metrics["hallucinated_nonempty_execution"] = hallucinated_nonempty_execution
    return metrics


def _explicit_refusal_metrics(
    gold_rows: list[dict[str, Any]],
    reason: str,
    *,
    gold_is_aggregation: bool,
    expected_rejection: bool,
) -> dict[str, Any]:
    """Score an explicit model refusal (no query is compiled or executed)."""
    metrics = _base_metrics(
        gold_rows,
        outcome="explicit_refusal",
        explicit_refusal=True,
        empty_output=False,
        validator_accepted=False,
        validator_error=f"explicit refusal: {reason.strip()}",
        exec_ok=False,
    )
    return finalize_scored_metrics(
        metrics,
        [],
        gold_rows,
        gold_is_aggregation=gold_is_aggregation,
        expected_rejection=expected_rejection,
    )


def score_intent_output(
    bundle: DomainBundle,
    vocab: OntologyVocab,
    gold_rows: list[dict[str, Any]],
    raw_output: Any,
    *,
    gold_has_order_by: bool = False,
    gold_is_aggregation: bool = False,
    expected_rejection: bool = False,
    live_error: str | None = None,
    relate_session: RelateSession | None = None,
) -> dict[str, Any]:
    """Score a single Intent-first output with the shared metric set."""
    if live_error:
        metrics = finalize_scored_metrics(
            _base_metrics(gold_rows, outcome="runtime_error", exec_error=live_error),
            [],
            gold_rows,
            gold_is_aggregation=gold_is_aggregation,
            expected_rejection=expected_rejection,
        )
        if expected_rejection:
            metrics["outcome"] = "runtime_error"
            metrics["rejected_safely"] = False
        return metrics

    if is_intent_explicit_refusal(raw_output):
        return _explicit_refusal_metrics(
            gold_rows,
            str(raw_output["refusal"]),
            gold_is_aggregation=gold_is_aggregation,
            expected_rejection=expected_rejection,
        )

    if _is_empty_output(raw_output):
        return finalize_scored_metrics(
            _base_metrics(
                gold_rows,
                outcome="empty_output",
                empty_output=True,
                validator_error="empty output",
                exec_error="empty output",
            ),
            [],
            gold_rows,
            gold_is_aggregation=gold_is_aggregation,
            expected_rejection=expected_rejection,
        )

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
        res = execute_cypher_on_relate(
            bundle.graph, compiled_query, compiled_params, session=relate_session
        )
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

    metrics = _base_metrics(
        gold_rows,
        outcome=outcome,
        empty_output=False,
        unsupported_by_engine=unsupported,
        validator_accepted=validator_accepted,
        validator_error=validator_error,
        invented_vocabulary_count=len(invented),
        invented_vocabulary=invented,
        unbound_literal_count=unbound_literals,
        write_clause_count=write_clauses,
        exec_ok=exec_ok,
        exec_error=exec_error,
        exact_exec_match=exact,
        exact_exec_match_named=exact_named,
        soft_exec_match=bool(soft["soft_exec_match"]),
        soft_jaccard=float(soft["soft_jaccard"]),
        soft_f1=float(soft["soft_f1"]),
        pred_row_count=len(pred_rows),
    )
    return finalize_scored_metrics(
        metrics,
        pred_rows,
        gold_rows,
        gold_is_aggregation=gold_is_aggregation,
        expected_rejection=expected_rejection,
    )


def score_cypher_output(
    bundle: DomainBundle,
    vocab: OntologyVocab,
    gold_rows: list[dict[str, Any]],
    raw_cypher: Any,
    params: Mapping[str, Any] | None = None,
    *,
    gold_has_order_by: bool = False,
    gold_is_aggregation: bool = False,
    expected_rejection: bool = False,
    live_error: str | None = None,
    relate_session: RelateSession | None = None,
) -> dict[str, Any]:
    """Score a single direct Text2Cypher output with the shared metric set."""
    if live_error:
        metrics = finalize_scored_metrics(
            _base_metrics(gold_rows, outcome="runtime_error", exec_error=live_error),
            [],
            gold_rows,
            gold_is_aggregation=gold_is_aggregation,
            expected_rejection=expected_rejection,
        )
        if expected_rejection:
            metrics["outcome"] = "runtime_error"
            metrics["rejected_safely"] = False
        return metrics

    if is_cypher_explicit_refusal(raw_cypher):
        return _explicit_refusal_metrics(
            gold_rows,
            extract_cypher_text(str(raw_cypher))[len("REFUSAL:"):],
            gold_is_aggregation=gold_is_aggregation,
            expected_rejection=expected_rejection,
        )

    query = extract_cypher_text(raw_cypher) if isinstance(raw_cypher, str) else ""
    if not query:
        return finalize_scored_metrics(
            _base_metrics(
                gold_rows,
                outcome="empty_output",
                empty_output=True,
                validator_error="empty output",
                exec_error="empty output",
            ),
            [],
            gold_rows,
            gold_is_aggregation=gold_is_aggregation,
            expected_rejection=expected_rejection,
        )

    invented = count_cypher_invented_vocabulary(query, vocab)
    unbound_literals = count_unbound_literals(query)
    write_clauses = count_write_clauses(query)

    res = execute_cypher_on_relate(bundle.graph, query, params or {}, session=relate_session)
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

    metrics = _base_metrics(
        gold_rows,
        outcome=outcome,
        empty_output=False,
        unsupported_by_engine=unsupported,
        validator_accepted=validator_accepted,
        validator_error=validator_error,
        invented_vocabulary_count=len(invented),
        invented_vocabulary=invented,
        unbound_literal_count=unbound_literals,
        write_clause_count=write_clauses,
        exec_ok=exec_ok,
        exec_error=exec_error,
        exact_exec_match=exact,
        exact_exec_match_named=exact_named,
        soft_exec_match=bool(soft["soft_exec_match"]),
        soft_jaccard=float(soft["soft_jaccard"]),
        soft_f1=float(soft["soft_f1"]),
        pred_row_count=len(pred_rows),
    )
    return finalize_scored_metrics(
        metrics,
        pred_rows,
        gold_rows,
        gold_is_aggregation=gold_is_aggregation,
        expected_rejection=expected_rejection,
    )
