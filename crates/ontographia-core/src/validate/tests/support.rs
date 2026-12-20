use crate::com::{CanonicalOntology, ClassDef, Datatype, PropertyDef, RelDef, RelPropertyDef};
use crate::intent::Intent;
use crate::intent::{
    Direction, FilterExpr, FilterOp, NodeRef, OrderBy, ReturnItem, SubPattern, TraverseStep,
};
use crate::validate::{build_ast, validate_intent};

pub(super) fn sample_ontology() -> CanonicalOntology {
    CanonicalOntology {
        classes: vec![ClassDef {
            name: "Person".into(),
            iri: None,
            super_classes: vec![],
            description: None,
            irdi: None,
            exact_mappings: vec![],
        }],
        relationships: vec![RelDef {
            name: "knows".into(),
            iri: None,
            from_class: Some("Person".into()),
            to_class: Some("Person".into()),
            direction: crate::com::RelDirection::Out,
            properties: vec![],
        }],
        properties: vec![
            PropertyDef {
                name: "name".into(),
                iri: None,
                owner_class: "Person".into(),
                datatype: Datatype::String,
                required: true,
                unique: false,
                identifier: false,
                unit: None,
                irdi: None,
                exact_mappings: vec![],
            },
            PropertyDef {
                name: "age".into(),
                iri: None,
                owner_class: "Person".into(),
                datatype: Datatype::Integer,
                required: false,
                unique: false,
                identifier: false,
                unit: None,
                irdi: None,
                exact_mappings: vec![],
            },
        ],
        constraints: vec![],
        namespaces: indexmap::IndexMap::new(),
        source: Default::default(),
    }
}

pub(super) fn sample_intent() -> Intent {
    Intent {
        start: NodeRef {
            class: "Person".into(),
            alias: "p".into(),
        },
        traverse: vec![TraverseStep {
            relationship: "knows".into(),
            direction: Direction::Out,
            from: None,
            to: NodeRef {
                class: "Person".into(),
                alias: "friend".into(),
            },
            alias: None,
            min_hops: None,
            max_hops: None,
        }],
        filter: vec![FilterExpr {
            alias: "p".into(),
            property: "age".into(),
            op: FilterOp::Gte,
            value: serde_json::json!(30),
        }],
        not_exists: vec![],
        r#return: vec![ReturnItem {
            alias: "friend".into(),
            property: Some("name".into()),
            aggregate: None,
            as_name: Some("name".into()),
        }],
        order_by: None,
        limit: Some(10),
        skip: None,
        optional: false,
        distinct: false,
    }
}

pub(super) fn part_usage_ontology() -> CanonicalOntology {
    CanonicalOntology {
        classes: vec![
            ClassDef {
                name: "Part".into(),
                iri: None,
                super_classes: vec![],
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
        ],
        relationships: vec![
            RelDef {
                name: "USES_ITEM".into(),
                iri: None,
                from_class: Some("Usage".into()),
                to_class: Some("Part".into()),
                direction: crate::com::RelDirection::Out,
                properties: vec![],
            },
            // Reverse hop used only to test a correlated alias at the
            // start of a sub-pattern without relying on inbound traversal.
            RelDef {
                name: "HAS_USAGE".into(),
                iri: None,
                from_class: Some("Part".into()),
                to_class: Some("Usage".into()),
                direction: crate::com::RelDirection::Out,
                properties: vec![],
            },
        ],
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
                name: "category_slug".into(),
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
                name: "match_method".into(),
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
        namespaces: indexmap::IndexMap::new(),
        source: Default::default(),
    }
}

/// Issue #190 fixture: `uses` carries `asserting_source` / `retrieved_at`,
/// so a traversed relationship has properties of its own.
pub(super) fn link_evidence_ontology() -> CanonicalOntology {
    CanonicalOntology {
        classes: vec![
            ClassDef {
                name: "Dataset".into(),
                iri: None,
                super_classes: vec![],
                description: None,
                irdi: None,
                exact_mappings: vec![],
            },
            ClassDef {
                name: "Robot".into(),
                iri: None,
                super_classes: vec![],
                description: None,
                irdi: None,
                exact_mappings: vec![],
            },
        ],
        relationships: vec![RelDef {
            name: "uses".into(),
            iri: None,
            from_class: Some("Dataset".into()),
            to_class: Some("Robot".into()),
            direction: crate::com::RelDirection::Out,
            properties: vec![
                RelPropertyDef {
                    name: "asserting_source".into(),
                    iri: None,
                    datatype: Datatype::Iri,
                    required: true,
                },
                RelPropertyDef {
                    name: "retrieved_at".into(),
                    iri: None,
                    datatype: Datatype::DateTime,
                    required: false,
                },
            ],
        }],
        properties: vec![
            PropertyDef {
                name: "id".into(),
                iri: None,
                owner_class: "Dataset".into(),
                datatype: Datatype::String,
                required: false,
                unique: false,
                identifier: false,
                unit: None,
                irdi: None,
                exact_mappings: vec![],
            },
            PropertyDef {
                name: "label".into(),
                iri: None,
                owner_class: "Dataset".into(),
                datatype: Datatype::String,
                required: false,
                unique: false,
                identifier: false,
                unit: None,
                irdi: None,
                exact_mappings: vec![],
            },
            PropertyDef {
                name: "id".into(),
                iri: None,
                owner_class: "Robot".into(),
                datatype: Datatype::String,
                required: false,
                unique: false,
                identifier: false,
                unit: None,
                irdi: None,
                exact_mappings: vec![],
            },
            PropertyDef {
                name: "label".into(),
                iri: None,
                owner_class: "Robot".into(),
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
        namespaces: indexmap::IndexMap::new(),
        source: Default::default(),
    }
}

/// The Intent behind `examples/link_evidence_intent.json`: which datasets
/// link to robot `so101`, and which source URL asserts each link.
pub(super) fn link_evidence_intent() -> Intent {
    Intent {
        start: node("Dataset", "d"),
        traverse: vec![step_with_alias(
            "uses",
            Direction::Out,
            node("Robot", "robot"),
            "link",
        )],
        filter: vec![filter("robot", "id", serde_json::json!("so101"))],
        not_exists: vec![],
        r#return: vec![
            ReturnItem {
                alias: "d".into(),
                property: Some("id".into()),
                aggregate: None,
                as_name: Some("dataset".into()),
            },
            ReturnItem {
                alias: "link".into(),
                property: Some("asserting_source".into()),
                aggregate: None,
                as_name: Some("source".into()),
            },
        ],
        order_by: Some(OrderBy {
            alias: "link".into(),
            property: Some("asserting_source".into()),
            descending: false,
        }),
        limit: None,
        skip: None,
        optional: false,
        distinct: false,
    }
}

pub(super) fn node(class: &str, alias: &str) -> NodeRef {
    NodeRef {
        class: class.into(),
        alias: alias.into(),
    }
}

pub(super) fn filter(alias: &str, property: &str, value: serde_json::Value) -> FilterExpr {
    FilterExpr {
        alias: alias.into(),
        property: property.into(),
        op: FilterOp::Eq,
        value,
    }
}

pub(super) fn step(relationship: &str, direction: Direction, to: NodeRef) -> TraverseStep {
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

pub(super) fn step_with_alias(
    relationship: &str,
    direction: Direction,
    to: NodeRef,
    alias: &str,
) -> TraverseStep {
    TraverseStep {
        alias: Some(alias.into()),
        ..step(relationship, direction, to)
    }
}

pub(super) fn usage_not_exists(start: NodeRef, to: NodeRef) -> SubPattern {
    SubPattern {
        start,
        traverse: vec![step("USES_ITEM", Direction::Out, to)],
        filter: vec![filter("u", "match_method", serde_json::json!("exact"))],
    }
}

/// The Intent from the issue text.
pub(super) fn not_exists_intent() -> Intent {
    Intent {
        start: node("Part", "part"),
        traverse: vec![],
        filter: vec![filter(
            "part",
            "category_slug",
            serde_json::json!("fasteners-and-hardware"),
        )],
        not_exists: vec![usage_not_exists(node("Usage", "u"), node("Part", "part"))],
        r#return: vec![ReturnItem {
            alias: "part".into(),
            property: Some("name".into()),
            aggregate: None,
            as_name: Some("part".into()),
        }],
        order_by: None,
        limit: Some(200),
        skip: None,
        optional: false,
        distinct: false,
    }
}

pub(super) fn emit(intent: Intent, dialect: crate::emit::Dialect) -> crate::ast::EmittedQuery {
    let ontology = part_usage_ontology();
    let validated = validate_intent(&ontology, intent).expect("validate");
    let ast = build_ast(&ontology, &validated).unwrap();
    crate::emit::emit_query(dialect, &ast, &validated.params).unwrap()
}

pub(super) fn model_lineage_ontology() -> CanonicalOntology {
    CanonicalOntology {
        classes: vec![
            ClassDef {
                name: "Model".into(),
                iri: None,
                super_classes: vec![],
                description: None,
                irdi: None,
                exact_mappings: vec![],
            },
            ClassDef {
                name: "Dataset".into(),
                iri: None,
                super_classes: vec![],
                description: None,
                irdi: None,
                exact_mappings: vec![],
            },
        ],
        relationships: vec![RelDef {
            name: "derived_from".into(),
            iri: None,
            from_class: Some("Model".into()),
            to_class: Some("Dataset".into()),
            direction: crate::com::RelDirection::Out,
            properties: vec![],
        }],
        properties: vec![],
        constraints: vec![],
        namespaces: indexmap::IndexMap::new(),
        source: Default::default(),
    }
}
