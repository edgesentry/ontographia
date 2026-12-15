use crate::emit::{Cypher25Emitter, QueryEmitter};
use crate::intent::{Direction, OrderBy, ReturnItem, SubPattern};
use crate::validate::{ERR_WHOLE_NODE_RETURN, build_ast, validate_intent};

use super::support::{
    filter, link_evidence_intent, link_evidence_ontology, node, step, step_with_alias,
};

// --- Issue #190: relationship properties on a traversed relationship.

#[test]
fn link_evidence_intent_emits_exact_cypher25() {
    let ont = link_evidence_ontology();
    let validated = validate_intent(&ont, link_evidence_intent()).expect("validate");
    let ast = build_ast(&ont, &validated).unwrap();
    let emitted = Cypher25Emitter.emit(&ast, &validated.params).unwrap();
    assert_eq!(
        emitted.query,
        "CYPHER 25\n\
         MATCH (d:Dataset)-[link:uses]->(robot:Robot)\n\
         FILTER robot.id = $param_0\n\
         RETURN d.id AS dataset, link.asserting_source AS source\n\
         ORDER BY link.asserting_source ASC"
    );
    assert_eq!(
        emitted.params.get("param_0"),
        Some(&serde_json::json!("so101"))
    );
}

#[test]
fn rejects_unknown_relationship_property_in_filter() {
    let ont = link_evidence_ontology();
    let mut intent = link_evidence_intent();
    intent.filter[0] = filter("link", "asserting_sourcee", serde_json::json!("x"));
    let err = validate_intent(&ont, intent).expect_err("unknown rel property");
    assert_eq!(
        err.to_string(),
        "validation error: unknown property 'asserting_sourcee' on relationship 'uses'"
    );
}

#[test]
fn rejects_unknown_relationship_property_in_return() {
    let ont = link_evidence_ontology();
    let mut intent = link_evidence_intent();
    intent.r#return[1].property = Some("nope".into());
    let err = validate_intent(&ont, intent).expect_err("unknown rel property");
    assert_eq!(
        err.to_string(),
        "validation error: unknown property 'nope' on relationship 'uses'"
    );
}

#[test]
fn rejects_unknown_relationship_property_in_order_by() {
    let ont = link_evidence_ontology();
    let mut intent = link_evidence_intent();
    intent.order_by = Some(OrderBy {
        alias: "link".into(),
        property: Some("nope".into()),
        descending: false,
    });
    let err = validate_intent(&ont, intent).expect_err("unknown rel property");
    assert_eq!(
        err.to_string(),
        "validation error: unknown property 'nope' on relationship 'uses' in order_by"
    );
}

#[test]
fn rejects_relationship_alias_colliding_with_node_alias() {
    let ont = link_evidence_ontology();
    // Collides with the start alias.
    let mut intent = link_evidence_intent();
    intent.traverse[0].alias = Some("d".into());
    let err = validate_intent(&ont, intent).expect_err("collision with start alias");
    assert_eq!(err.to_string(), "validation error: duplicate alias: d");

    // Collides with a later node alias of the main pattern.
    let mut intent = link_evidence_intent();
    intent.traverse[0].alias = Some("robot".into());
    let err = validate_intent(&ont, intent).expect_err("collision with to alias");
    assert_eq!(err.to_string(), "validation error: duplicate alias: robot");

    // Collides with a node alias bound inside not_exists.
    let mut intent = link_evidence_intent();
    intent.traverse[0].alias = Some("u".into());
    intent.not_exists = vec![SubPattern {
        start: node("Robot", "robot2"),
        traverse: vec![step("uses", Direction::In, node("Dataset", "u"))],
        filter: vec![],
    }];
    let err = validate_intent(&ont, intent).expect_err("collision with not_exists alias");
    assert_eq!(err.to_string(), "validation error: duplicate alias: u");
}

#[test]
fn rejects_relationship_alias_on_variable_length_step() {
    let ont = link_evidence_ontology();
    for (min_hops, max_hops) in [(Some(1), None), (None, Some(3)), (Some(1), Some(3))] {
        let mut intent = link_evidence_intent();
        intent.traverse[0].min_hops = min_hops;
        intent.traverse[0].max_hops = max_hops;
        let err = validate_intent(&ont, intent).expect_err("variable-length step with alias");
        let msg = err.to_string();
        assert!(
            msg.contains("relationship alias 'link'") && msg.contains("single-hop step"),
            "hops=({min_hops:?}, {max_hops:?}): {msg}"
        );
    }
    // Both bounds exactly 1 stays a single hop and is allowed.
    let mut intent = link_evidence_intent();
    intent.traverse[0].min_hops = Some(1);
    intent.traverse[0].max_hops = Some(1);
    validate_intent(&ont, intent).expect("explicit single hop");
}

#[test]
fn rejects_relationship_alias_inside_not_exists() {
    let ont = link_evidence_ontology();
    let mut intent = link_evidence_intent();
    intent.not_exists = vec![SubPattern {
        start: node("Dataset", "other"),
        traverse: vec![step_with_alias(
            "uses",
            Direction::Out,
            node("Robot", "other_robot"),
            "other_link",
        )],
        filter: vec![],
    }];
    let err = validate_intent(&ont, intent).expect_err("alias inside not_exists");
    assert_eq!(
        err.to_string(),
        "validation error: not_exists[0]: relationship alias is not supported in a sub-pattern"
    );
}

#[test]
fn rejects_whole_relationship_return() {
    let ont = link_evidence_ontology();
    let mut intent = link_evidence_intent();
    intent.r#return[1] = ReturnItem {
        alias: "link".into(),
        property: None,
        aggregate: None,
        as_name: Some("the_link".into()),
    };
    let err = validate_intent(&ont, intent).expect_err("whole-relationship return");
    assert_eq!(
        err.to_string(),
        "validation error: return alias 'link' is a relationship alias and needs a property"
    );
}

#[test]
fn rejects_whole_node_return() {
    let ont = link_evidence_ontology();
    let mut intent = link_evidence_intent();
    const EXPECTED_ALIAS: &str = "d";
    intent.r#return[0] = ReturnItem {
        alias: EXPECTED_ALIAS.into(),
        property: None,
        aggregate: None,
        as_name: Some("the_dataset".into()),
    };
    let err = validate_intent(&ont, intent).expect_err("whole-node return must be rejected");
    let msg = err.to_string();
    assert_eq!(
        msg,
        format!(
            "validation error: {ERR_WHOLE_NODE_RETURN}: return alias '{EXPECTED_ALIAS}' is a node alias and needs a property"
        )
    );
}

#[test]
fn rejects_collect_whole_node_return() {
    let ont = link_evidence_ontology();
    let mut intent = link_evidence_intent();
    const EXPECTED_ALIAS: &str = "d";
    intent.r#return[0] = ReturnItem {
        alias: EXPECTED_ALIAS.into(),
        property: None,
        aggregate: Some(crate::intent::AggregateFn::Collect),
        as_name: Some("datasets".into()),
    };
    let err =
        validate_intent(&ont, intent).expect_err("collect on whole node must be rejected");
    let msg = err.to_string();
    assert!(msg.contains(ERR_WHOLE_NODE_RETURN), "{msg}");
    assert!(msg.contains(&format!("'{EXPECTED_ALIAS}'")), "{msg}");
}

#[test]
fn accepts_count_on_node_alias_without_property() {
    let ont = link_evidence_ontology();
    let mut intent = link_evidence_intent();
    intent.r#return = vec![ReturnItem {
        alias: "d".into(),
        property: None,
        aggregate: Some(crate::intent::AggregateFn::Count),
        as_name: Some("dataset_count".into()),
    }];
    intent.order_by = None;
    validate_intent(&ont, intent).expect("count(node) without property must remain valid");
}

#[test]
fn rejects_whole_relationship_order_by() {
    let ont = link_evidence_ontology();
    let mut intent = link_evidence_intent();
    intent.order_by = Some(OrderBy {
        alias: "link".into(),
        property: None,
        descending: false,
    });
    let err = validate_intent(&ont, intent).expect_err("whole-relationship order_by");
    assert_eq!(
        err.to_string(),
        "validation error: order_by alias 'link' is a relationship alias and needs a property"
    );
}

#[test]
fn rejects_order_by_on_unprojected_relationship_alias() {
    let ont = link_evidence_ontology();
    let mut intent = link_evidence_intent();
    intent.r#return.truncate(1);
    let err = validate_intent(&ont, intent).expect_err("unprojected rel order_by");
    assert_eq!(
        err.to_string(),
        "validation error: order_by alias 'link' is not projected in return"
    );
}

#[test]
fn filter_on_relationship_property_is_parameter_bound() {
    let ont = link_evidence_ontology();
    let mut intent = link_evidence_intent();
    intent.filter = vec![
        filter(
            "link",
            "asserting_source",
            serde_json::json!("https://example.org/datasets/a"),
        ),
        filter("robot", "id", serde_json::json!("so101")),
    ];
    let validated = validate_intent(&ont, intent).expect("validate");
    // Main filters keep their Intent-order numbering: the relationship
    // filter is just another filter.
    assert_eq!(
        validated.params.get("param_0"),
        Some(&serde_json::json!("https://example.org/datasets/a"))
    );
    assert_eq!(
        validated.params.get("param_1"),
        Some(&serde_json::json!("so101"))
    );
    let ast = build_ast(&ont, &validated).unwrap();
    let emitted = Cypher25Emitter.emit(&ast, &validated.params).unwrap();
    assert_eq!(
        emitted.query,
        "CYPHER 25\n\
         MATCH (d:Dataset)-[link:uses]->(robot:Robot)\n\
         FILTER link.asserting_source = $param_0 AND robot.id = $param_1\n\
         RETURN d.id AS dataset, link.asserting_source AS source\n\
         ORDER BY link.asserting_source ASC"
    );
}

#[test]
fn accepts_aggregates_over_relationship_properties() {
    let ont = link_evidence_ontology();
    let mut intent = link_evidence_intent();
    intent.r#return = vec![
        ReturnItem {
            alias: "d".into(),
            property: Some("id".into()),
            aggregate: None,
            as_name: Some("dataset".into()),
        },
        ReturnItem {
            alias: "link".into(),
            property: Some("asserting_source".into()),
            aggregate: Some(crate::intent::AggregateFn::Collect),
            as_name: Some("sources".into()),
        },
    ];
    intent.order_by = None;
    let validated = validate_intent(&ont, intent).expect("validate");
    let ast = build_ast(&ont, &validated).unwrap();
    let emitted = Cypher25Emitter.emit(&ast, &validated.params).unwrap();
    assert!(
        emitted
            .query
            .contains("collect(link.asserting_source) AS sources"),
        "{}",
        emitted.query
    );
}

#[test]
fn rejects_hostile_relationship_alias() {
    let ont = link_evidence_ontology();
    let mut intent = link_evidence_intent();
    intent.traverse[0].alias = Some("link} //".into());
    let err = validate_intent(&ont, intent).expect_err("hostile traverse.alias");
    let msg = err.to_string();
    assert!(
        msg.contains("invalid Cypher identifier") && msg.contains("traverse.alias"),
        "{msg}"
    );
}

#[test]
fn rejects_filter_on_unknown_relationship_alias() {
    let ont = link_evidence_ontology();
    let mut intent = link_evidence_intent();
    intent.filter[0].alias = "ghost_link".into();
    let err = validate_intent(&ont, intent).expect_err("unknown rel alias");
    assert_eq!(
        err.to_string(),
        "validation error: filter alias not in pattern: ghost_link"
    );
}
