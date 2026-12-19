from __future__ import annotations

import json
import os
from datetime import datetime, timezone
from pathlib import Path
from typing import Any, Mapping, Sequence

from examples.llm.eval.relate_executor import RelateSession, execute_cypher_on_relate

from .bundles import load_domain_bundles
from .constants import CAVEAT_TEXT, RECORDINGS_DIR, UNSUPPORTED_DENOMINATOR_RULE
from .models import FairnessMismatchError
from .recordings import default_recording_path, load_and_verify_recording
from .reporting import aggregate_rows
from .scoring import score_cypher_output, score_intent_output
from .value_linking import (
    _add_value_link_fields,
    make_relate_value_lookup,
    score_value_linked_intent_output,
)
from .vocabulary import extract_ontology_vocab, gold_query_has_order_by, intent_has_aggregation


def run_comparison(
    *,
    domains: Sequence[str] = ("lerobot_mujoco", "lerobot_mujoco_large", "manufacturing"),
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
        relate_session = RelateSession(bundle.graph).__enter__()
        vocab = extract_ontology_vocab(bundle.ontology)
        gold_rows_by_id: dict[str, list[dict[str, Any]]] = {}
        gold_ordered_by_id: dict[str, bool] = {}
        gold_is_agg_by_id: dict[str, bool] = {}
        for q in bundle.questions:
            if q.expected_rejection:
                gold_rows_by_id[q.id] = []
                gold_ordered_by_id[q.id] = False
                gold_is_agg_by_id[q.id] = False
                continue
            if q.intent is None:
                raise ValueError(f"positive question missing gold intent: {bundle.domain}/{q.id}")
            built = bundle.engine.build(q.intent)
            gold_res = execute_cypher_on_relate(
                bundle.graph,
                built["query"],
                built.get("params") or {},
                session=relate_session,
            )
            if not gold_res.ok:
                raise RuntimeError(
                    f"gold query failed on Relate for {bundle.domain}/{q.id}: "
                    f"[{gold_res.error_kind}] {gold_res.error}"
                )
            gold_rows_by_id[q.id] = gold_res.rows
            gold_ordered_by_id[q.id] = gold_query_has_order_by(str(built["query"]))
            gold_is_agg_by_id[q.id] = intent_has_aggregation(q.intent)

        arm_docs: dict[str, dict[str, Any]] = {}
        for arm in ("intent_first", "direct_text2cypher"):
            if live:
                eff_model = model_id or os.environ.get("OPENAI_MODEL", "gpt-4o-mini")
                eff_base = base_url or os.environ.get("OPENAI_BASE_URL", "http://127.0.0.1:4000/v1")
                eff_key = api_key or os.environ.get("OPENAI_API_KEY", "")
                if not eff_key:
                    raise ValueError("OPENAI_API_KEY (or --api-key) is required in --live mode")
                from examples.llm.eval import comparison_harness as _ch

                doc = _ch.run_live_arm(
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

        value_lookup = make_relate_value_lookup(bundle, relate_session)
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
                        gold_is_aggregation=gold_is_agg_by_id[q.id],
                        expected_rejection=q.expected_rejection,
                        live_error=live_err,
                        relate_session=relate_session,
                    )
                elif arm == "intent_first+value_linking":
                    metrics = score_value_linked_intent_output(
                        bundle,
                        vocab,
                        gold_rows_by_id[q.id],
                        entry.get("intent") if isinstance(entry, Mapping) else None,
                        gold_has_order_by=gold_ordered_by_id[q.id],
                        gold_is_aggregation=gold_is_agg_by_id[q.id],
                        expected_rejection=q.expected_rejection,
                        live_error=live_err,
                        value_lookup=value_lookup,
                        relate_session=relate_session,
                    )
                else:
                    metrics = score_cypher_output(
                        bundle,
                        vocab,
                        gold_rows_by_id[q.id],
                        entry.get("cypher") if isinstance(entry, Mapping) else None,
                        entry.get("params") if isinstance(entry, Mapping) else None,
                        gold_has_order_by=gold_ordered_by_id[q.id],
                        gold_is_aggregation=gold_is_agg_by_id[q.id],
                        expected_rejection=q.expected_rejection,
                        live_error=live_err,
                        relate_session=relate_session,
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
                    "category": q.category,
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
        relate_session.close()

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
