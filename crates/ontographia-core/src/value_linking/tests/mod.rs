mod determinism_and_binding;
mod reject;
mod repair;
mod untouched;

use super::{LookupQuery, ValueLookup};
use crate::com::{
    CanonicalOntology, ClassDef, Datatype, PropertyDef, RelDef, RelDirection, RelPropertyDef,
    SourceMetadata,
};
use crate::intent::{FilterExpr, FilterOp, Intent, NodeRef, ReturnItem};
use indexmap::IndexMap;
use std::cell::RefCell;
use std::collections::HashMap;

#[derive(Default)]
struct FakeLookup {
    counts: HashMap<(String, String), u64>,
    queries: RefCell<Vec<LookupQuery>>,
}

impl FakeLookup {
    fn with_count(mut self, class: &str, property: &str, count: u64) -> Self {
        self.counts
            .insert((class.to_string(), property.to_string()), count);
        self
    }
}

impl ValueLookup for FakeLookup {
    fn count(&self, query: &LookupQuery) -> Result<u64, String> {
        self.queries.borrow_mut().push(query.clone());
        let key = query
            .cypher
            .strip_prefix("MATCH (n:`")
            .and_then(|rest| rest.split_once("`) WHERE n.`"))
            .map(|(class, rest)| {
                let property = rest
                    .split("` = $value RETURN count(n) AS c")
                    .next()
                    .unwrap_or(rest);
                (class.to_string(), property.to_string())
            });
        Ok(key
            .and_then(|key| self.counts.get(&key).copied())
            .unwrap_or(0))
    }
}

fn ontology() -> CanonicalOntology {
    CanonicalOntology {
        classes: vec![
            ClassDef {
                name: "Robot".into(),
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
            name: "uses".into(),
            iri: None,
            from_class: Some("Dataset".into()),
            to_class: Some("Robot".into()),
            direction: RelDirection::Out,
            properties: vec![
                RelPropertyDef {
                    name: "asserting_source".into(),
                    iri: None,
                    datatype: Datatype::String,
                    required: false,
                },
                RelPropertyDef {
                    name: "label".into(),
                    iri: None,
                    datatype: Datatype::String,
                    required: false,
                },
            ],
        }],
        properties: vec![
            PropertyDef {
                name: "id".into(),
                iri: None,
                owner_class: "Robot".into(),
                datatype: Datatype::String,
                required: true,
                unique: true,
                identifier: true,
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
            PropertyDef {
                name: "nickname".into(),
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
                name: "serial_digits".into(),
                iri: None,
                owner_class: "Robot".into(),
                datatype: Datatype::Integer,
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
                owner_class: "Dataset".into(),
                datatype: Datatype::String,
                required: true,
                unique: true,
                identifier: true,
                unit: None,
                irdi: None,
                exact_mappings: vec![],
            },
        ],
        constraints: vec![],
        namespaces: IndexMap::new(),
        source: SourceMetadata::default(),
    }
}

fn robot_intent(property: &str, op: FilterOp, value: serde_json::Value) -> Intent {
    Intent {
        start: NodeRef {
            class: "Robot".into(),
            alias: "r".into(),
        },
        traverse: vec![],
        filter: vec![FilterExpr {
            alias: "r".into(),
            property: property.into(),
            op,
            value,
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
    }
}

fn so101_on_label() -> Intent {
    robot_intent("label", FilterOp::Eq, serde_json::json!("SO-101"))
}
