use super::{ontology, so101_on_label, FakeLookup};
use crate::intent::{Direction, FilterExpr, FilterOp, Intent, NodeRef, ReturnItem, TraverseStep};
use crate::value_linking::{link_values, ValueCandidate, ValueRepair};

#[test]
fn rewrites_identifier_value_from_label_and_records_repair() {
    let lookup = FakeLookup::default().with_count("Robot", "id", 1);
    let linked = link_values(&ontology(), so101_on_label(), &lookup).unwrap();
    assert_eq!(linked.intent.filter[0].property, "id");
    assert_eq!(
        linked.repairs,
        vec![ValueRepair {
            alias: "r".into(),
            class: "Robot".into(),
            original_property: "label".into(),
            new_property: "id".into(),
            value: "SO-101".into(),
        }]
    );
}

#[test]
fn value_present_on_chosen_property_is_unchanged() {
    let lookup = FakeLookup::default().with_count("Robot", "label", 1);
    let linked = link_values(&ontology(), so101_on_label(), &lookup).unwrap();
    assert_eq!(linked.intent, so101_on_label());
    assert!(linked.repairs.is_empty());
    assert_eq!(lookup.queries.borrow().len(), 1);
}

#[test]
fn class_without_declared_identifier_cannot_be_repaired() {
    let mut ontology = ontology();
    for property in &mut ontology.properties {
        if property.owner_class == "Robot" && property.name == "id" {
            property.identifier = false;
        }
    }
    let lookup = FakeLookup::default().with_count("Robot", "id", 1);
    let err = link_values(&ontology, so101_on_label(), &lookup).unwrap_err();
    assert_eq!(err.code, "no_identifier_declared");
    assert_eq!(
        err.candidates,
        vec![ValueCandidate {
            class: "Robot".into(),
            property: "id".into(),
            count: 1,
        }]
    );
}

#[test]
fn branching_traverse_from_alias_is_linked_on_the_branch_class() {
    let branch_step = |alias: &str, from: Option<&str>| TraverseStep {
        relationship: "uses".into(),
        direction: Direction::Out,
        from: from.map(str::to_owned),
        to: NodeRef {
            class: "Robot".into(),
            alias: alias.into(),
        },
        alias: None,
        min_hops: None,
        max_hops: None,
    };
    let intent = Intent {
        start: NodeRef {
            class: "Dataset".into(),
            alias: "d".into(),
        },
        traverse: vec![branch_step("r1", None), branch_step("r2", Some("d"))],
        filter: vec![FilterExpr {
            alias: "r2".into(),
            property: "label".into(),
            op: FilterOp::Eq,
            value: serde_json::json!("SO-101"),
        }],
        not_exists: vec![],
        r#return: vec![ReturnItem {
            alias: "r1".into(),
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
    let lookup = FakeLookup::default().with_count("Robot", "id", 1);
    let linked = link_values(&ontology(), intent, &lookup).unwrap();
    assert_eq!(linked.intent.filter[0].property, "id");
    assert_eq!(linked.intent.traverse[1].from.as_deref(), Some("d"));
    assert_eq!(linked.repairs.len(), 1);
    assert_eq!(linked.repairs[0].alias, "r2");
    assert_eq!(linked.repairs[0].class, "Robot");
}
