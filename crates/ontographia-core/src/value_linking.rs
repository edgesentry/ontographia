use crate::com::{CanonicalOntology, Datatype};
use crate::intent::{FilterOp, Intent};
use crate::validate::validate_intent;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fmt;

/// One parameter-bound, read-only count query used by value linking.
///
/// Class labels and property names are ontology-controlled identifiers in the
/// Cypher text. The filter literal is carried only in `params["value"]` and is
/// never interpolated into the query string.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LookupQuery {
    pub cypher: String,
    pub params: serde_json::Map<String, serde_json::Value>,
}

/// Read-only graph lookup abstraction supplied by the caller.
pub trait ValueLookup {
    fn count(&self, query: &LookupQuery) -> Result<u64, String>;
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LinkedIntent {
    pub intent: Intent,
    pub repairs: Vec<ValueRepair>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ValueRepair {
    pub alias: String,
    pub class: String,
    pub original_property: String,
    pub new_property: String,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ValueCandidate {
    pub class: String,
    pub property: String,
    pub count: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ValueLinkFilter {
    pub alias: String,
    pub class: String,
    pub property: String,
    pub value: String,
}

/// Machine-readable value-linking failure.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ValueLinkError {
    pub code: String,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filter: Option<ValueLinkFilter>,
    #[serde(default)]
    pub candidates: Vec<ValueCandidate>,
}

impl ValueLinkError {
    fn invalid_intent(message: String) -> Self {
        Self {
            code: "invalid_intent".to_string(),
            message,
            filter: None,
            candidates: vec![],
        }
    }

    fn lookup_error(filter: ValueLinkFilter, message: String) -> Self {
        Self {
            code: "lookup_error".to_string(),
            message,
            filter: Some(filter),
            candidates: vec![],
        }
    }

    fn value_not_found(filter: ValueLinkFilter, candidates: Vec<ValueCandidate>) -> Self {
        Self {
            code: "value_not_found".to_string(),
            message: format!(
                "value {:?} does not match the declared identifier for class '{}'",
                filter.value, filter.class
            ),
            filter: Some(filter),
            candidates,
        }
    }

    fn value_ambiguous(filter: ValueLinkFilter, candidates: Vec<ValueCandidate>) -> Self {
        Self {
            code: "value_ambiguous".to_string(),
            message: format!(
                "value {:?} is ambiguous for class '{}'",
                filter.value, filter.class
            ),
            filter: Some(filter),
            candidates,
        }
    }
}

impl fmt::Display for ValueLinkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for ValueLinkError {}

fn backtick_ident(name: &str) -> String {
    let mut out = String::with_capacity(name.len() + 2);
    out.push('`');
    for ch in name.chars() {
        if ch == '`' {
            out.push_str("``");
        } else {
            out.push(ch);
        }
    }
    out.push('`');
    out
}

fn lookup_query(class: &str, property: &str, value: &str) -> LookupQuery {
    let mut params = serde_json::Map::new();
    params.insert(
        "value".to_string(),
        serde_json::Value::String(value.to_string()),
    );
    LookupQuery {
        cypher: format!(
            "MATCH (n:{}) WHERE n.{} = $value RETURN count(n) AS c",
            backtick_ident(class),
            backtick_ident(property)
        ),
        params,
    }
}

fn count_value(
    lookup: &dyn ValueLookup,
    filter: &ValueLinkFilter,
    class: &str,
    property: &str,
) -> Result<u64, Box<ValueLinkError>> {
    let query = lookup_query(class, property, &filter.value);
    lookup
        .count(&query)
        .map_err(|message| Box::new(ValueLinkError::lookup_error(filter.clone(), message)))
}

/// Deterministically repair string equality filters to the class identifier,
/// or reject values that cannot be linked unambiguously.
///
/// This pass is opt-in. It validates the Intent first, only examines filters in
/// the main pattern whose alias is a node alias, and never inspects relationship
/// filters or filters inside `not_exists`.
pub fn link_values(
    ontology: &CanonicalOntology,
    mut intent: Intent,
    lookup: &dyn ValueLookup,
) -> Result<LinkedIntent, Box<ValueLinkError>> {
    if let Err(err) = validate_intent(ontology, intent.clone()) {
        return Err(Box::new(ValueLinkError::invalid_intent(err.to_string())));
    }

    let mut class_by_alias: HashMap<String, String> = HashMap::new();
    class_by_alias.insert(intent.start.alias.clone(), intent.start.class.clone());
    for step in &intent.traverse {
        class_by_alias.insert(step.to.alias.clone(), step.to.class.clone());
    }

    let mut repairs = Vec::new();
    for index in 0..intent.filter.len() {
        let (op, alias, original_property, value) = {
            let filter = &intent.filter[index];
            (
                filter.op,
                filter.alias.clone(),
                filter.property.clone(),
                filter.value.as_str().map(str::to_owned),
            )
        };
        if op != FilterOp::Eq {
            continue;
        }
        let Some(value) = value else {
            continue;
        };
        let Some(class) = class_by_alias.get(&alias).cloned() else {
            continue;
        };
        let Some(property_def) = ontology.resolve_property(&class, &original_property) else {
            continue;
        };
        if property_def.datatype != Datatype::String {
            continue;
        }

        let link_filter = ValueLinkFilter {
            alias: alias.clone(),
            class: class.clone(),
            property: original_property.clone(),
            value: value.clone(),
        };

        let chosen_count = count_value(lookup, &link_filter, &class, &original_property)?;
        if chosen_count > 0 {
            continue;
        }

        // Candidate properties are restricted to string properties declared on
        // the class (including inherited declarations) and sorted by name so the
        // lookup and candidate order do not depend on ontology authoring order.
        let mut string_properties = ontology
            .properties_for_class(&class)
            .into_iter()
            .filter(|property| property.datatype == Datatype::String)
            .collect::<Vec<_>>();
        string_properties.sort_by(|left, right| left.name.cmp(&right.name));

        let identifier_properties = string_properties
            .iter()
            .filter(|property| property.identifier)
            .map(|property| property.name.clone())
            .collect::<Vec<_>>();
        let identifier = if identifier_properties.len() == 1 {
            Some(identifier_properties[0].clone())
        } else {
            None
        };

        let mut counts: Vec<(String, u64)> = Vec::with_capacity(string_properties.len());
        for property in &string_properties {
            let count = if property.name == original_property {
                chosen_count
            } else {
                count_value(lookup, &link_filter, &class, &property.name)?
            };
            counts.push((property.name.clone(), count));
        }

        let candidates = counts
            .iter()
            .filter(|(_, count)| *count > 0)
            .map(|(property, count)| ValueCandidate {
                class: class.clone(),
                property: property.clone(),
                count: *count,
            })
            .collect::<Vec<_>>();

        let identifier_count = identifier
            .as_ref()
            .and_then(|id| counts.iter().find(|(property, _)| property == id))
            .map(|(_, count)| *count)
            .unwrap_or(0);
        let non_identifier_positive = identifier.as_ref().is_some_and(|id| {
            counts
                .iter()
                .any(|(property, count)| property != id && *count > 0)
        });

        let can_repair = identifier.as_ref().is_some_and(|id| {
            id != &original_property && identifier_count == 1 && !non_identifier_positive
        });
        let repair_identifier = if can_repair { identifier } else { None };
        if let Some(identifier_property) = repair_identifier {
            intent.filter[index].property = identifier_property.clone();
            repairs.push(ValueRepair {
                alias,
                class,
                original_property,
                new_property: identifier_property,
                value,
            });
            continue;
        }

        let ambiguous = identifier_count > 1 || (identifier_count == 1 && non_identifier_positive);
        if ambiguous {
            return Err(Box::new(ValueLinkError::value_ambiguous(
                link_filter,
                candidates,
            )));
        }
        return Err(Box::new(ValueLinkError::value_not_found(
            link_filter,
            candidates,
        )));
    }

    Ok(LinkedIntent { intent, repairs })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::com::{ClassDef, PropertyDef, RelDef, RelDirection, RelPropertyDef, SourceMetadata};
    use crate::intent::{Direction, FilterExpr, NodeRef, ReturnItem, SubPattern, TraverseStep};
    use crate::Engine;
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
                },
                ClassDef {
                    name: "Dataset".into(),
                    iri: None,
                    super_classes: vec![],
                    description: None,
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
                },
                PropertyDef {
                    name: "label".into(),
                    iri: None,
                    owner_class: "Robot".into(),
                    datatype: Datatype::String,
                    required: false,
                    unique: false,
                    identifier: false,
                },
                PropertyDef {
                    name: "nickname".into(),
                    iri: None,
                    owner_class: "Robot".into(),
                    datatype: Datatype::String,
                    required: false,
                    unique: false,
                    identifier: false,
                },
                PropertyDef {
                    name: "serial_digits".into(),
                    iri: None,
                    owner_class: "Robot".into(),
                    datatype: Datatype::Integer,
                    required: false,
                    unique: false,
                    identifier: false,
                },
                PropertyDef {
                    name: "id".into(),
                    iri: None,
                    owner_class: "Dataset".into(),
                    datatype: Datatype::String,
                    required: true,
                    unique: true,
                    identifier: true,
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
    fn ambiguous_identifier_count_is_rejected_with_candidates() {
        let lookup = FakeLookup::default().with_count("Robot", "id", 2);
        let err = link_values(&ontology(), so101_on_label(), &lookup).unwrap_err();
        assert_eq!(err.code, "value_ambiguous");
        assert_eq!(
            err.candidates,
            vec![ValueCandidate {
                class: "Robot".into(),
                property: "id".into(),
                count: 2,
            }]
        );
        let filter = err.filter.unwrap();
        assert_eq!(filter.alias, "r");
        assert_eq!(filter.class, "Robot");
        assert_eq!(filter.property, "label");
        assert_eq!(filter.value, "SO-101");
    }

    #[test]
    fn identifier_and_other_property_match_is_ambiguous() {
        let lookup = FakeLookup::default()
            .with_count("Robot", "id", 1)
            .with_count("Robot", "nickname", 1);
        let err = link_values(&ontology(), so101_on_label(), &lookup).unwrap_err();
        assert_eq!(err.code, "value_ambiguous");
        assert_eq!(
            err.candidates,
            vec![
                ValueCandidate {
                    class: "Robot".into(),
                    property: "id".into(),
                    count: 1,
                },
                ValueCandidate {
                    class: "Robot".into(),
                    property: "nickname".into(),
                    count: 1,
                },
            ]
        );
    }

    #[test]
    fn absent_value_is_rejected_with_empty_candidates() {
        let lookup = FakeLookup::default();
        let err = link_values(&ontology(), so101_on_label(), &lookup).unwrap_err();
        assert_eq!(err.code, "value_not_found");
        assert!(err.candidates.is_empty());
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
        assert_eq!(err.code, "value_not_found");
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

    #[test]
    fn same_input_twice_gives_identical_output() {
        let lookup = FakeLookup::default().with_count("Robot", "id", 1);
        let first = link_values(&ontology(), so101_on_label(), &lookup).unwrap();
        let second = link_values(&ontology(), so101_on_label(), &lookup).unwrap();
        assert_eq!(first, second);
        assert_eq!(
            serde_json::to_string(&first).unwrap(),
            serde_json::to_string(&second).unwrap()
        );
    }

    #[test]
    fn lookup_query_is_parameter_bound_and_never_interpolates_literal() {
        let lookup = FakeLookup::default().with_count("Robot", "id", 1);
        let _ = link_values(&ontology(), so101_on_label(), &lookup).unwrap();
        let queries = lookup.queries.borrow();
        assert!(!queries.is_empty());
        for query in queries.iter() {
            assert!(query.cypher.contains("$value"));
            assert!(!query.cypher.contains("SO-101"));
            assert_eq!(
                query.params.get("value"),
                Some(&serde_json::Value::String("SO-101".into()))
            );
        }
        assert!(queries.iter().any(|query| {
            query.cypher == "MATCH (n:`Robot`) WHERE n.`id` = $value RETURN count(n) AS c"
        }));
    }

    #[test]
    fn engine_build_output_is_unchanged_by_value_linking_module() {
        let engine = Engine::new(ontology());
        let before = engine
            .build(so101_on_label(), crate::emit::Dialect::Cypher25)
            .unwrap();
        let lookup = FakeLookup::default().with_count("Robot", "id", 1);
        let linked = engine.link_values(so101_on_label(), &lookup).unwrap();
        assert_eq!(linked.intent.filter[0].property, "id");
        let after = engine
            .build(so101_on_label(), crate::emit::Dialect::Cypher25)
            .unwrap();
        assert_eq!(before.query, after.query);
        assert_eq!(before.params, after.params);
        assert!(after.query.contains("r.label = $param_0"));
    }
}
