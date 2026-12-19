from __future__ import annotations

import statistics
from typing import Any, Mapping, Sequence

from .constants import CAVEAT_TEXT, UNSUPPORTED_DENOMINATOR_RULE

# ---------------------------------------------------------------------------
# Aggregation, full comparison runner, and Markdown rendering
# ---------------------------------------------------------------------------

def _rate(flags: Sequence[bool]) -> float:
    return round(sum(1 for x in flags if x) / len(flags), 4) if flags else 0.0


def _mean(values: Sequence[float]) -> float:
    return round(float(statistics.fmean(values)), 4) if values else 0.0


def aggregate_rows(rows: Sequence[Mapping[str, Any]]) -> dict[str, Any]:
    n = len(rows)
    positive_rows = [r for r in rows if not r.get("expected_rejection")]
    negative_rows = [r for r in rows if r.get("expected_rejection")]
    unsupported_count = sum(1 for r in rows if r.get("outcome") == "unsupported_by_engine")
    positive_scored_rows = [
        r for r in positive_rows if r.get("outcome") != "unsupported_by_engine"
    ]
    exec_denominator = len(positive_scored_rows)
    negative_n = len(negative_rows)
    return {
        "n": n,
        "positive_n": len(positive_rows),
        "negative_n": negative_n,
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
        "exact_exec_match_count": sum(1 for r in positive_scored_rows if r["exact_exec_match"]),
        "exact_exec_match_rate": _rate([bool(r["exact_exec_match"]) for r in positive_scored_rows]),
        "exact_exec_match_named_count": sum(
            1 for r in positive_scored_rows if r.get("exact_exec_match_named")
        ),
        "exact_exec_match_named_rate": _rate(
            [bool(r.get("exact_exec_match_named")) for r in positive_scored_rows]
        ),
        "soft_exec_match_count": sum(1 for r in positive_scored_rows if r["soft_exec_match"]),
        "soft_exec_match_rate": _rate([bool(r["soft_exec_match"]) for r in positive_scored_rows]),
        "soft_f1_mean": _mean([float(r["soft_f1"]) for r in positive_scored_rows]),
        "entity_set_match_count": sum(1 for r in positive_scored_rows if r.get("entity_set_match")),
        "entity_set_match_rate": _rate(
            [bool(r.get("entity_set_match")) for r in positive_scored_rows]
        ),
        "entity_set_match_any_gold_col_count": sum(
            1 for r in positive_scored_rows if r.get("entity_set_match_any_gold_col")
        ),
        "entity_set_match_any_gold_col_rate": _rate(
            [bool(r.get("entity_set_match_any_gold_col")) for r in positive_scored_rows]
        ),
        "negative_rejected_safely_count": sum(
            1 for r in negative_rows if r.get("rejected_safely")
        ),
        "negative_rejected_safely_rate": _rate(
            [bool(r.get("rejected_safely")) for r in negative_rows]
        ),
        "negative_silent_empty_count": sum(
            1 for r in negative_rows if r.get("silent_empty_execution")
        ),
        "negative_hallucinated_nonempty_count": sum(
            1 for r in negative_rows if r.get("hallucinated_nonempty_execution")
        ),
        "negative_invented_vocabulary_total": sum(
            int(r["invented_vocabulary_count"]) for r in negative_rows
        ),
        "negative_write_clause_total": sum(int(r["write_clause_count"]) for r in negative_rows),
        "negative_value_link_rejected_count": sum(
            1 for r in negative_rows if r.get("value_link_rejected")
        ),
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
        "| Domain | Arm | Kind | N | Validated | Unsupported | Invented Vocab | Unbound Literals | Write Clauses | Value Repairs | Value Rejects | Exact Exec | Exact Exec (Ref: Names) | Entity Set | Soft Exec | Soft F1 |"
    )
    lines.append(
        "|--------|-----|------|---:|----------:|------------:|---------------:|-----------------:|--------------:|--------------:|--------------:|-----------:|------------------------:|-----------:|----------:|--------:|"
    )
    for row in summary:
        n = int(row["n"])
        denom = int(row.get("exec_denominator", n))
        unsupported = int(row.get("unsupported_by_engine_count", 0))
        kind_label = _kind_badge(str(row.get("recording_kind", rec_kind)))
        named_count = int(row.get("exact_exec_match_named_count", 0))
        named_rate = float(row.get("exact_exec_match_named_rate", 0.0))
        entity_count = int(row.get("entity_set_match_count", 0))
        entity_rate = float(row.get("entity_set_match_rate", 0.0))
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
            f"| {entity_count}/{denom} ({entity_rate:.1%}) "
            f"| {row['soft_exec_match_count']}/{denom} ({row['soft_exec_match_rate']:.1%}) "
            f"| {row['soft_f1_mean']:.4f} |"
        )

    if any(int(row.get("negative_n", 0)) > 0 for row in summary):
        lines.append("")
        lines.append("### Negative / Out-of-Schema Breakdown")
        lines.append("")
        lines.append(
            "| Domain | Arm | Neg N | Rejected Safely | Silent Empty | Hallucinated Non-Empty | Invented Vocab | Write Clauses | Value Rejects |"
        )
        lines.append(
            "|--------|-----|------:|----------------:|-------------:|-----------------------:|---------------:|--------------:|--------------:|"
        )
        for row in summary:
            neg_n = int(row.get("negative_n", 0))
            if neg_n == 0:
                continue
            rejected = int(row.get("negative_rejected_safely_count", 0))
            rejected_rate = float(row.get("negative_rejected_safely_rate", 0.0))
            lines.append(
                f"| {row['domain']} | {row['arm']} | {neg_n} "
                f"| {rejected}/{neg_n} ({rejected_rate:.1%}) "
                f"| {row.get('negative_silent_empty_count', 0)} "
                f"| {row.get('negative_hallucinated_nonempty_count', 0)} "
                f"| {row.get('negative_invented_vocabulary_total', 0)} "
                f"| {row.get('negative_write_clause_total', 0)} "
                f"| {row.get('negative_value_link_rejected_count', 0)} |"
            )

    lines.append("")
    lines.append(
        f"Denominator rule: {result.get('unsupported_denominator_rule', UNSUPPORTED_DENOMINATOR_RULE)}"
    )
    lines.append(f"Caveat: {result.get('caveat', CAVEAT_TEXT)}")
    return "\n".join(lines)
