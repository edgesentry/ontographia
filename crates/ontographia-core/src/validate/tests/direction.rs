use crate::emit::{Cypher25Emitter, QueryEmitter};
use crate::intent::{Direction, Intent, ReturnItem};
use crate::validate::{build_ast, validate_intent};

use super::support::{model_lineage_ontology, node, part_usage_ontology, step};

#[test]
fn inbound_traverse_at_range_validates_and_emits_cypher() {
    let ont = model_lineage_ontology();
    let intent = Intent {
        start: node("Dataset", "ds"),
        traverse: vec![step("derived_from", Direction::In, node("Model", "m"))],
        filter: vec![],
        not_exists: vec![],
        r#return: vec![ReturnItem {
            alias: "m".into(),
            property: None,
            aggregate: Some(crate::intent::AggregateFn::Count),
            as_name: None,
        }],
        order_by: None,
        limit: None,
        skip: None,
        optional: false,
        distinct: false,
    };
    let validated = validate_intent(&ont, intent).expect("inbound at to_class");
    let ast = build_ast(&ont, &validated).unwrap();
    let emitted = Cypher25Emitter.emit(&ast, &validated.params).unwrap();
    assert_eq!(
        emitted.query,
        "CYPHER 25\nMATCH (ds:Dataset)<-[:derived_from]-(m:Model)\nRETURN count(m)"
    );
}

#[test]
fn both_traverse_allows_either_end() {
    let ont = model_lineage_ontology();
    let from_dataset = Intent {
        start: node("Dataset", "ds"),
        traverse: vec![step("derived_from", Direction::Both, node("Model", "m"))],
        filter: vec![],
        not_exists: vec![],
        r#return: vec![ReturnItem {
            alias: "m".into(),
            property: None,
            aggregate: Some(crate::intent::AggregateFn::Count),
            as_name: None,
        }],
        order_by: None,
        limit: None,
        skip: None,
        optional: false,
        distinct: false,
    };
    validate_intent(&ont, from_dataset).expect("both from to_class end");

    let from_model = Intent {
        start: node("Model", "m"),
        traverse: vec![step("derived_from", Direction::Both, node("Dataset", "ds"))],
        filter: vec![],
        not_exists: vec![],
        r#return: vec![ReturnItem {
            alias: "ds".into(),
            property: None,
            aggregate: Some(crate::intent::AggregateFn::Count),
            as_name: None,
        }],
        order_by: None,
        limit: None,
        skip: None,
        optional: false,
        distinct: false,
    };
    validate_intent(&ont, from_model).expect("both from from_class end");
}

#[test]
fn wrong_end_outbound_from_range_is_rejected() {
    let ont = model_lineage_ontology();
    let intent = Intent {
        start: node("Dataset", "ds"),
        traverse: vec![step("derived_from", Direction::Out, node("Model", "m"))],
        filter: vec![],
        not_exists: vec![],
        r#return: vec![],
        order_by: None,
        limit: None,
        skip: None,
        optional: false,
        distinct: false,
    };
    let err = validate_intent(&ont, intent).unwrap_err();
    assert!(
        err.to_string().contains("direction 'out'")
            && err.to_string().contains("from_class 'Model'")
            && err.to_string().contains("to_class 'Dataset'"),
        "{err}"
    );
}

#[test]
fn multi_hop_mixing_inbound_and_outbound() {
    let ont = part_usage_ontology();
    let intent = Intent {
        start: node("Usage", "u"),
        traverse: vec![
            step("USES_ITEM", Direction::Out, node("Part", "part")),
            step("USES_ITEM", Direction::In, node("Usage", "u2")),
        ],
        filter: vec![],
        not_exists: vec![],
        r#return: vec![ReturnItem {
            alias: "u2".into(),
            property: Some("match_method".into()),
            aggregate: None,
            as_name: None,
        }],
        order_by: None,
        limit: None,
        skip: None,
        optional: false,
        distinct: false,
    };
    let validated = validate_intent(&ont, intent).expect("in then out");
    let ast = build_ast(&ont, &validated).unwrap();
    let emitted = Cypher25Emitter.emit(&ast, &validated.params).unwrap();
    assert_eq!(
        emitted.query,
        "CYPHER 25\n\
         MATCH (u:Usage)-[:USES_ITEM]->(part:Part)<-[:USES_ITEM]-(u2:Usage)\n\
         RETURN u2.match_method"
    );
}
