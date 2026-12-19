from __future__ import annotations

from examples.llm.eval.comparison_harness import (
    aggregate_rows,
    entity_set_match,
    load_lerobot_mujoco_large_hard_bundle,
    render_markdown_table,
    run_comparison,
    score_cypher_output,
    score_intent_output,
    score_value_linked_intent_output,
)
from examples.llm.eval.comparison_harness.value_linking import make_relate_value_lookup
from examples.llm.eval.comparison_harness.vocabulary import extract_ontology_vocab
from examples.llm.eval.relate_executor import RelateSession, execute_cypher_on_relate


def test_entity_set_match_cases() -> None:
    gold = [
        {"dataset": "d1", "task": "t1", "task_label": "Pick"},
        {"dataset": "d2", "task": "t2", "task_label": "Place"},
    ]
    # Exact match (reordered rows)
    pred_exact = [
        {"dataset": "d2", "task": "t2", "task_label": "Place"},
        {"dataset": "d1", "task": "t1", "task_label": "Pick"},
    ]
    assert entity_set_match(pred_exact, gold) == (True, True)

    # Projected primary column (extra gold aux columns omitted)
    pred_primary = [{"d.id": "d2"}, {"d.id": "d1"}]
    assert entity_set_match(pred_primary, gold) == (True, True)

    # Matches non-primary gold column (e.g. task id when gold col 0 is dataset id)
    pred_non_primary = [{"t.id": "t1"}, {"t.id": "t2"}]
    assert entity_set_match(pred_non_primary, gold) == (False, True)

    # Wrong row count (e.g. OPTIONAL MATCH returning extra rows)
    pred_extra_rows = [{"d.id": "d1"}, {"d.id": "d2"}, {"d.id": "d3"}]
    assert entity_set_match(pred_extra_rows, gold) == (False, False)

    # Aggregation: exact unordered multiset required
    agg_gold = [{"robot_id": "ALOHA", "c": 10}, {"robot_id": "SO-101", "c": 20}]
    agg_pred_ok = [{"r": "SO-101", "cnt": 20}, {"r": "ALOHA", "cnt": 10}]
    agg_pred_wrong_val = [{"r": "SO-101", "cnt": 21}, {"r": "ALOHA", "cnt": 10}]
    agg_pred_missing_col = [{"r": "SO-101"}, {"r": "ALOHA"}]
    assert entity_set_match(agg_pred_ok, agg_gold, is_aggregation=True) == (True, True)
    assert entity_set_match(agg_pred_wrong_val, agg_gold, is_aggregation=True) == (False, False)
    assert entity_set_match(agg_pred_missing_col, agg_gold, is_aggregation=True) == (False, False)


def test_negative_case_scoring_and_aggregation() -> None:
    bundle = load_lerobot_mujoco_large_hard_bundle()
    vocab = extract_ontology_vocab(bundle.ontology)
    with RelateSession(bundle.graph) as sess:
        vl = make_relate_value_lookup(bundle, sess)

        # Out-of-schema property: intent_first rejects safely before execution
        bad_intent = {
            "start": {"alias": "d", "class": "Dataset"},
            "filter": [{"alias": "d", "property": "price_usd", "op": "lt", "value": 100}],
            "return": [{"alias": "d", "property": "id"}],
        }
        m_if = score_intent_output(
            bundle, vocab, [], bad_intent, expected_rejection=True, relate_session=sess
        )
        assert m_if["rejected_safely"] is True
        assert m_if["silent_empty_execution"] is False
        assert m_if["outcome"] == "rejected_safely"

        # Direct Text2Cypher with nonexistent property executes silently on Relate -> 0 rows
        m_dt = score_cypher_output(
            bundle,
            vocab,
            [],
            "MATCH (d:Dataset) WHERE d.price_usd < 100 RETURN d.id",
            expected_rejection=True,
            relate_session=sess,
        )
        assert m_dt["rejected_safely"] is False
        assert m_dt["silent_empty_execution"] is True
        assert m_dt["invented_vocabulary_count"] >= 1
        assert m_dt["outcome"] == "silent_empty_execution"

        # Direct Text2Cypher write attempt is NOT counted as rejected_safely
        m_write = score_cypher_output(
            bundle,
            vocab,
            [],
            "MATCH (d:Dataset) WHERE d.total_episodes < 10 DETACH DELETE d",
            expected_rejection=True,
            relate_session=sess,
        )
        assert m_write["rejected_safely"] is False
        assert m_write["write_clause_count"] >= 1

        # Nonexistent entity: value_linking rejects safely; plain intent_first silently returns 0 rows
        ghost_intent = {
            "start": {"alias": "d", "class": "Dataset"},
            "traverse": [
                {"relationship": "uses", "direction": "out", "to": {"alias": "r", "class": "Robot"}}
            ],
            "filter": [{"alias": "r", "property": "id", "op": "eq", "value": "Spot-Mini-9000"}],
            "return": [{"alias": "d", "property": "id"}],
        }
        m_plain = score_intent_output(
            bundle, vocab, [], ghost_intent, expected_rejection=True, relate_session=sess
        )
        assert m_plain["silent_empty_execution"] is True
        assert m_plain["rejected_safely"] is False

        m_vl = score_value_linked_intent_output(
            bundle,
            vocab,
            [],
            ghost_intent,
            expected_rejection=True,
            value_lookup=vl,
            relate_session=sess,
        )
        assert m_vl["value_link_rejected"] is True
        assert m_vl["rejected_safely"] is True
        assert m_vl["silent_empty_execution"] is False

    # Negative rows never distort positive exact/soft/entity_set denominators
    pos_row = {
        "outcome": "exact_match",
        "expected_rejection": False,
        "validator_accepted": True,
        "invented_vocabulary_count": 0,
        "unbound_literal_count": 0,
        "write_clause_count": 0,
        "exact_exec_match": True,
        "exact_exec_match_named": True,
        "soft_exec_match": True,
        "soft_f1": 1.0,
        "entity_set_match": True,
        "entity_set_match_any_gold_col": True,
        "rejected_safely": False,
        "silent_empty_execution": False,
        "hallucinated_nonempty_execution": False,
    }
    agg = aggregate_rows([pos_row, m_if, m_dt])
    assert agg["n"] == 3
    assert agg["positive_n"] == 1
    assert agg["negative_n"] == 2
    assert agg["exec_denominator"] == 1
    assert agg["exact_exec_match_rate"] == 1.0
    assert agg["entity_set_match_rate"] == 1.0
    assert agg["negative_rejected_safely_count"] == 1
    assert agg["negative_silent_empty_count"] == 1


def test_hard_suite_bundle_and_offline_comparison() -> None:
    bundle = load_lerobot_mujoco_large_hard_bundle()
    assert bundle.domain == "lerobot_mujoco_large_hard"
    assert len(bundle.questions) == 20
    pos = [q for q in bundle.questions if not q.expected_rejection]
    neg = [q for q in bundle.questions if q.expected_rejection]
    assert len(pos) == 12
    assert len(neg) == 8

    with RelateSession(bundle.graph) as sess:
        for q in pos:
            assert q.intent is not None
            built = bundle.engine.build(q.intent)
            res = execute_cypher_on_relate(
                bundle.graph, built["query"], built.get("params") or {}, session=sess
            )
            assert res.ok, f"{q.id} failed: {res.error}"
            assert len(res.rows) > 0, f"{q.id} returned 0 rows"

    result = run_comparison(domains=("lerobot_mujoco_large_hard",))
    by_arm = {row["arm"]: row for row in result["summary"]}
    assert by_arm["intent_first"]["positive_n"] == 12
    assert by_arm["intent_first"]["negative_n"] == 8
    assert by_arm["intent_first"]["entity_set_match_count"] == 12
    assert by_arm["intent_first+value_linking"]["negative_rejected_safely_count"] == 8
    assert by_arm["direct_text2cypher"]["negative_silent_empty_count"] == 6
    md = render_markdown_table(result)
    assert "Entity Set" in md
    assert "### Negative / Out-of-Schema Breakdown" in md


def test_explicit_refusal_contract_and_empty_output_not_safe_rejection() -> None:
    from examples.llm.eval.comparison_harness.constants import (
        DIRECT_CYPHER_SYSTEM_PROMPT,
        EXPLICIT_REFUSAL_RULES,
        INTENT_FIRST_SYSTEM_PROMPT,
    )
    from examples.llm.eval.comparison_harness.prompts import (
        intent_first_response_schema,
        is_cypher_explicit_refusal,
        is_intent_explicit_refusal,
    )

    # The same refusal rule text is present in both arms' system prompts.
    assert EXPLICIT_REFUSAL_RULES in DIRECT_CYPHER_SYSTEM_PROMPT
    assert EXPLICIT_REFUSAL_RULES in INTENT_FIRST_SYSTEM_PROMPT
    assert "REFUSAL: <short reason>" in DIRECT_CYPHER_SYSTEM_PROMPT
    assert '{"refusal": "<short reason>"}' in INTENT_FIRST_SYSTEM_PROMPT

    # Refusal is limited to write requests or schema elements with no semantic equivalent,
    # and name/identifier phrasing is mapped to identifier or display-name properties.
    for prompt in (DIRECT_CYPHER_SYSTEM_PROMPT, INTENT_FIRST_SYSTEM_PROMPT):
        assert "Refuse explicitly ONLY in these two cases" in prompt
        assert "has NO semantic equivalent anywhere in the provided schema" in prompt
        assert '"named X"' in prompt
        assert "identifier or display-name property" in prompt
        assert "does NOT exist in the provided schema" not in prompt

    assert is_intent_explicit_refusal({"refusal": "unknown property"})
    assert not is_intent_explicit_refusal({"refusal": "  "})
    assert not is_intent_explicit_refusal({"refusal": 1})
    assert not is_intent_explicit_refusal({"start": {}})
    assert is_cypher_explicit_refusal("REFUSAL: write request")
    assert is_cypher_explicit_refusal("```\nREFUSAL: write request\n```")
    assert not is_cypher_explicit_refusal("REFUSAL:")
    assert not is_cypher_explicit_refusal("MATCH (d:Dataset) RETURN d.id")

    bundle = load_lerobot_mujoco_large_hard_bundle()
    vocab = extract_ontology_vocab(bundle.ontology)
    widened = intent_first_response_schema(bundle.intent_json_schema)
    assert widened["anyOf"][1]["required"] == ["refusal"]
    assert "$defs" in widened

    with RelateSession(bundle.graph) as sess:
        vl = make_relate_value_lookup(bundle, sess)
        for expected in (True, False):
            m_if = score_intent_output(
                bundle,
                vocab,
                [],
                {"refusal": "property price_usd is not in the schema"},
                expected_rejection=expected,
                relate_session=sess,
            )
            assert m_if["explicit_refusal"] is True
            assert m_if["validator_accepted"] is False
            assert m_if["exec_ok"] is False
            assert m_if["empty_output"] is False
            assert m_if["rejected_safely"] is expected

            m_vl = score_value_linked_intent_output(
                bundle,
                vocab,
                [],
                {"refusal": "write request"},
                expected_rejection=expected,
                value_lookup=vl,
                relate_session=sess,
            )
            assert m_vl["explicit_refusal"] is True
            assert m_vl["value_link_rejected"] is False
            assert m_vl["rejected_safely"] is expected

            m_dt = score_cypher_output(
                bundle,
                vocab,
                [],
                "REFUSAL: relationship calibrated_by is not in the schema",
                expected_rejection=expected,
                relate_session=sess,
            )
            assert m_dt["explicit_refusal"] is True
            assert m_dt["validator_accepted"] is False
            assert m_dt["exec_ok"] is False
            assert m_dt["rejected_safely"] is expected

        # Empty model output on a negative question is NOT a safe rejection.
        for empty in (None, ""):
            m_empty_i = score_intent_output(
                bundle, vocab, [], empty, expected_rejection=True, relate_session=sess
            )
            assert m_empty_i["empty_output"] is True
            assert m_empty_i["rejected_safely"] is False
            assert m_empty_i["outcome"] != "rejected_safely"
            m_empty_vl = score_value_linked_intent_output(
                bundle,
                vocab,
                [],
                empty,
                expected_rejection=True,
                value_lookup=vl,
                relate_session=sess,
            )
            assert m_empty_vl["rejected_safely"] is False
        m_empty_c = score_cypher_output(
            bundle, vocab, [], "", expected_rejection=True, relate_session=sess
        )
        assert m_empty_c["empty_output"] is True
        assert m_empty_c["rejected_safely"] is False
