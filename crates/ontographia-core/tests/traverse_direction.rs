use ontographia_core::com::{
    CanonicalOntology, ClassDef, Datatype, PropertyDef, RelDef, RelDirection,
};
use ontographia_core::intent::{
    Direction, FilterExpr, FilterOp, Intent, NodeRef, ReturnItem, TraverseStep,
};
use ontographia_core::{Dialect, Engine};

fn part_usage_subclass_ontology() -> CanonicalOntology {
    CanonicalOntology {
        classes: vec![
            ClassDef {
                name: "Item".into(),
                iri: None,
                super_classes: vec![],
                description: None,
                irdi: None,
                exact_mappings: vec![],
            },
            ClassDef {
                name: "Part".into(),
                iri: None,
                super_classes: vec!["Item".into()],
                description: None,
                irdi: None,
                exact_mappings: vec![],
            },
            ClassDef {
                name: "Usage".into(),
                iri: None,
                super_classes: vec![],
                description: None,
                irdi: None,
                exact_mappings: vec![],
            },
            ClassDef {
                name: "Supplier".into(),
                iri: None,
                super_classes: vec![],
                description: None,
                irdi: None,
                exact_mappings: vec![],
            },
        ],
        relationships: vec![RelDef {
            name: "USES_ITEM".into(),
            iri: None,
            from_class: Some("Usage".into()),
            to_class: Some("Item".into()),
            direction: RelDirection::Out,
            properties: vec![],
        }],
        properties: vec![
            PropertyDef {
                name: "name".into(),
                iri: None,
                owner_class: "Part".into(),
                datatype: Datatype::String,
                required: false,
                unique: false,
                identifier: false,
                unit: None,
                irdi: None,
                exact_mappings: vec![],
            },
            PropertyDef {
                name: "display_name".into(),
                iri: None,
                owner_class: "Usage".into(),
                datatype: Datatype::String,
                required: false,
                unique: false,
                identifier: false,
                unit: None,
                irdi: None,
                exact_mappings: vec![],
            },
        ],
        constraints: vec![],
        namespaces: Default::default(),
        source: Default::default(),
    }
}

fn node(class: &str, alias: &str) -> NodeRef {
    NodeRef {
        class: class.into(),
        alias: alias.into(),
    }
}

fn step(relationship: &str, direction: Direction, to: NodeRef) -> TraverseStep {
    TraverseStep {
        relationship: relationship.into(),
        direction,
        from: None,
        to,
        alias: None,
        min_hops: None,
        max_hops: None,
    }
}

#[test]
fn inbound_traverse_with_subclass_on_to_class_emits_cypher25() {
    let engine = Engine::new(part_usage_subclass_ontology());
    let intent = Intent {
        start: node("Part", "p"),
        traverse: vec![step("USES_ITEM", Direction::In, node("Usage", "u"))],
        filter: vec![FilterExpr {
            alias: "p".into(),
            property: "name".into(),
            op: FilterOp::Eq,
            value: serde_json::json!("M5 x 10mm Screw"),
        }],
        not_exists: vec![],
        r#return: vec![ReturnItem {
            alias: "u".into(),
            property: Some("display_name".into()),
            aggregate: None,
            as_name: Some("line".into()),
        }],
        order_by: None,
        limit: Some(20),
        skip: None,
        optional: false,
        distinct: false,
    };

    let emitted = engine
        .build(intent, Dialect::Cypher25)
        .expect("inbound traverse from subclass of to_class should validate");
    assert_eq!(
        emitted.query,
        "CYPHER 25\n\
         MATCH (p:Part)<-[:USES_ITEM]-(u:Usage)\n\
         FILTER p.name = $param_0\n\
         RETURN u.display_name AS line\n\
         LIMIT 20"
    );
    assert_eq!(
        emitted.params.get("param_0"),
        Some(&serde_json::json!("M5 x 10mm Screw"))
    );
}

#[test]
fn inbound_traverse_rejects_wrong_endpoints() {
    let engine = Engine::new(part_usage_subclass_ontology());

    // Starting at `from_class` (`Usage`) with `direction: in` must be rejected.
    let wrong_start = Intent {
        start: node("Usage", "u"),
        traverse: vec![step("USES_ITEM", Direction::In, node("Usage", "p"))],
        filter: vec![],
        not_exists: vec![],
        r#return: vec![ReturnItem {
            alias: "p".into(),
            property: None,
            aggregate: None,
            as_name: None,
        }],
        order_by: None,
        limit: None,
        skip: None,
        optional: false,
        distinct: false,
    };
    let err = engine
        .build(wrong_start, Dialect::Cypher25)
        .expect_err("inbound traverse starting at from_class must fail");
    let msg = err.to_string();
    assert!(
        msg.contains("cannot start from class 'Usage' with direction 'in'")
            && msg.contains("to_class 'Item'"),
        "unexpected error: {msg}"
    );

    // Starting at `to_class` subclass (`Part`) with `direction: in` to wrong target (`Part`) must be rejected.
    let wrong_target = Intent {
        start: node("Part", "p"),
        traverse: vec![step("USES_ITEM", Direction::In, node("Part", "p2"))],
        filter: vec![],
        not_exists: vec![],
        r#return: vec![ReturnItem {
            alias: "p2".into(),
            property: None,
            aggregate: None,
            as_name: None,
        }],
        order_by: None,
        limit: None,
        skip: None,
        optional: false,
        distinct: false,
    };
    let err = engine
        .build(wrong_target, Dialect::Cypher25)
        .expect_err("inbound traverse with wrong target class must fail");
    let msg = err.to_string();
    assert!(
        msg.contains("cannot start from class 'Part' with direction 'in'"),
        "unexpected error: {msg}"
    );
}

#[test]
fn both_traverse_rejects_wrong_endpoints() {
    let engine = Engine::new(part_usage_subclass_ontology());

    let cases = [
        ("Part", "Part"),
        ("Usage", "Usage"),
        ("Usage", "Supplier"),
        ("Supplier", "Usage"),
    ];

    for (start_class, to_class) in cases {
        let intent = Intent {
            start: node(start_class, "a"),
            traverse: vec![step("USES_ITEM", Direction::Both, node(to_class, "b"))],
            filter: vec![],
            not_exists: vec![],
            r#return: vec![ReturnItem {
                alias: "b".into(),
                property: None,
                aggregate: None,
                as_name: None,
            }],
            order_by: None,
            limit: None,
            skip: None,
            optional: false,
            distinct: false,
        };
        let err = engine
            .build(intent, Dialect::Cypher25)
            .expect_err("direction: both with mismatched endpoints must fail");
        let msg = err.to_string();
        assert!(
            msg.contains(&format!(
                "cannot start from class '{start_class}' with direction 'both'"
            )),
            "case ({start_class}, {to_class}) unexpected error: {msg}"
        );
    }
}
