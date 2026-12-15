use super::{ontology, robot_intent, FakeLookup};
use crate::intent::{
    Direction, FilterExpr, FilterOp, Intent, NodeRef, ReturnItem, SubPattern, TraverseStep,
};
use crate::value_linking::link_values;

#[test]
fn non_string_and_non_eq_filters_are_untouched_without_lookup() {
    for intent in [
        robot_intent("serial_digits", FilterOp::Eq, serde_json::json!(101)),
        robot_intent("serial_digits", FilterOp::Eq, serde_json::json!("101")),
        robot_intent("label", FilterOp::Neq, serde_json::json!("SO-101")),
    ] {
        let lookup = FakeLookup::default();
        let linked = link_values(&ontology(), intent.clone(), &lookup).unwrap();
        assert_eq!(linked.intent, intent);
        assert!(linked.repairs.is_empty());
        assert!(lookup.queries.borrow().is_empty());
    }
}

#[test]
fn relationship_alias_filter_is_untouched_without_lookup() {
    let intent = Intent {
        start: NodeRef {
            class: "Dataset".into(),
            alias: "d".into(),
        },
        traverse: vec![TraverseStep {
            relationship: "uses".into(),
            direction: Direction::Out,
            from: None,
            to: NodeRef {
                class: "Robot".into(),
                alias: "r".into(),
            },
            alias: Some("link".into()),
            min_hops: None,
            max_hops: None,
        }],
        filter: vec![FilterExpr {
            alias: "link".into(),
            property: "label".into(),
            op: FilterOp::Eq,
            value: serde_json::json!("SO-101"),
        }],
        not_exists: vec![],
        r#return: vec![ReturnItem {
            alias: "r".into(),
            property: Some("id".into()),
            aggregate: None,
            as_name: None,
        }],
        order_by: None,
        limit: None,
        skip: None,
        optional: false,
        distinct: false,
    };
    let lookup = FakeLookup::default();
    let linked = link_values(&ontology(), intent.clone(), &lookup).unwrap();
    assert_eq!(linked.intent, intent);
    assert!(lookup.queries.borrow().is_empty());
}

#[test]
fn not_exists_filter_is_untouched_without_lookup() {
    let intent = Intent {
        start: NodeRef {
            class: "Dataset".into(),
            alias: "d".into(),
        },
        traverse: vec![],
        filter: vec![],
        not_exists: vec![SubPattern {
            start: NodeRef {
                class: "Dataset".into(),
                alias: "d".into(),
            },
            traverse: vec![TraverseStep {
                relationship: "uses".into(),
                direction: Direction::Out,
                from: None,
                to: NodeRef {
                    class: "Robot".into(),
                    alias: "r2".into(),
                },
                alias: None,
                min_hops: None,
                max_hops: None,
            }],
            filter: vec![FilterExpr {
                alias: "r2".into(),
                property: "label".into(),
                op: FilterOp::Eq,
                value: serde_json::json!("SO-101"),
            }],
        }],
        r#return: vec![ReturnItem {
            alias: "d".into(),
            property: Some("id".into()),
            aggregate: None,
            as_name: None,
        }],
        order_by: None,
        limit: None,
        skip: None,
        optional: false,
        distinct: false,
    };
    let lookup = FakeLookup::default();
    let linked = link_values(&ontology(), intent.clone(), &lookup).unwrap();
    assert_eq!(linked.intent, intent);
    assert!(lookup.queries.borrow().is_empty());
}
