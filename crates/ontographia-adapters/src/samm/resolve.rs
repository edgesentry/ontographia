//! Characteristic resolution: mapping a declared or standard characteristic
//! to a COM datatype (with allowed values) or to a declared entity class,
//! plus the pre-assembly validation pass over every declared property and
//! characteristic.

use ontographia_core::com::{Datatype, UnitMetadata};
use ontographia_core::error::{OntographiaError, Result};

use super::graph::{collection_items, Graph, Node, RDF_LANGSTRING};
use super::model::{standard_kind, CharKind, Model};
use super::{key_of_iri, local_name, samm_char_local, unsupported};
use crate::turtle_owl::{is_datatype_iri, xsd_datatype};

pub(super) enum Resolved {
    Scalar {
        datatype: Datatype,
        allowed: Option<Vec<serde_json::Value>>,
        unit: Option<UnitMetadata>,
    },
    Entity {
        class_iri: String,
    },
}

/// The use site a characteristic is resolved for. Error messages name it:
/// the `samm:Property` whose `samm:characteristic` references it, or the
/// declaration of the characteristic itself when the validation pass
/// checks it directly (it may not be used by any property).
pub(super) enum UsedBy<'a> {
    Property(&'a str),
    Declaration(&'a str),
}

impl UsedBy<'_> {
    /// Label of the use site that leads an error message.
    fn label(&self) -> String {
        match self {
            UsedBy::Property(name) => format!("samm:Property '{name}'"),
            UsedBy::Declaration(name) => format!("characteristic '{name}'"),
        }
    }

    /// Trailing `(used by …)` clause for messages that lead with the
    /// characteristic; empty when the characteristic's own declaration is
    /// checked, because the message already names it.
    fn clause(&self) -> String {
        match self {
            UsedBy::Property(name) => format!(" (used by samm:Property '{name}')"),
            UsedBy::Declaration(_) => String::new(),
        }
    }
}

/// Validate every declared `samm:Property` and every declared
/// characteristic before COM assembly — including the ones used only by
/// operations or not used at all: a declared property must have a
/// `samm:characteristic` that resolves, and a declared characteristic must
/// resolve on its own (undeclared entity target, unsupported `samm-c`
/// kind, missing `samm:dataType`, …), with the same errors as the
/// reachable ones. Valid models are unchanged.
pub(super) fn validate_declarations(graph: &Graph, model: &Model) -> Result<()> {
    for entry in model.properties.values() {
        let Some(characteristic) = &entry.characteristic else {
            return Err(OntographiaError::Validation(format!(
                "samm:Property '{}' has no samm:characteristic",
                entry.name
            )));
        };
        let mut path = Vec::new();
        resolve_characteristic(
            graph,
            model,
            characteristic,
            UsedBy::Property(&entry.name),
            &mut path,
        )?;
    }
    for (key, entry) in &model.characteristics {
        let mut path = vec![key.clone()];
        resolve_kind(
            graph,
            model,
            &entry.kind,
            &entry.name,
            key,
            UsedBy::Declaration(&entry.name),
            &mut path,
        )?;
    }
    Ok(())
}

pub(super) fn resolve_characteristic(
    graph: &Graph,
    model: &Model,
    node: &Node,
    used_by: UsedBy<'_>,
    path: &mut Vec<String>,
) -> Result<Resolved> {
    let key = node.key();
    if path.iter().any(|visited| visited == &key) {
        return Err(OntographiaError::Validation(format!(
            "recursive characteristic chain at '{}'{}",
            node.display(),
            used_by.clause()
        )));
    }
    path.push(key);
    let resolved = resolve_node(graph, model, node, used_by, path);
    path.pop();
    resolved
}

fn resolve_node(
    graph: &Graph,
    model: &Model,
    node: &Node,
    used_by: UsedBy<'_>,
    path: &mut Vec<String>,
) -> Result<Resolved> {
    let key = node.key();
    let kind = if let Some(entry) = model.characteristics.get(&key) {
        Some(entry.kind.clone())
    } else {
        match node {
            Node::Iri(iri) => samm_char_local(iri).map(standard_kind),
            _ => None,
        }
    };
    let Some(kind) = kind else {
        return Err(OntographiaError::Validation(format!(
            "{} references characteristic '{}' which is not declared",
            used_by.label(),
            node.display()
        )));
    };
    let name = model
        .characteristics
        .get(&key)
        .map(|entry| entry.name.clone())
        .unwrap_or_else(|| node.display().to_string());
    resolve_kind(graph, model, &kind, &name, &key, used_by, path)
}

/// Resolve one declared characteristic. `path` guards against recursive
/// characteristic chains (`samm-c:elementCharacteristic` cycles).
fn resolve_kind(
    graph: &Graph,
    model: &Model,
    kind: &CharKind,
    name: &str,
    subject_key: &str,
    used_by: UsedBy<'_>,
    path: &mut Vec<String>,
) -> Result<Resolved> {
    match kind {
        CharKind::FixedScalar(datatype) => Ok(Resolved::Scalar {
            datatype: datatype.clone(),
            allowed: None,
            unit: None,
        }),
        CharKind::UnitReference => {
            let unit = match graph.char_single(subject_key, "unit", name)? {
                Some(node) => {
                    let Some(iri) = node.iri() else {
                        return Err(OntographiaError::Validation(format!(
                            "samm-c:UnitReference '{name}'{} has a non-IRI samm-c:unit",
                            used_by.clause()
                        )));
                    };
                    Some(UnitMetadata {
                        qudt_uri: Some(iri.to_string()),
                        ucum_code: None,
                    })
                }
                None => None,
            };
            Ok(Resolved::Scalar {
                datatype: Datatype::Iri,
                allowed: None,
                unit,
            })
        }
        CharKind::Code => {
            let datatype_iri = xsd_datatype_iri(graph, subject_key, name, &used_by)?;
            Ok(Resolved::Scalar {
                datatype: xsd_datatype(local_name(&datatype_iri)),
                allowed: None,
                unit: None,
            })
        }
        CharKind::Enumeration => {
            let datatype_iri = xsd_datatype_iri(graph, subject_key, name, &used_by)?;
            let allowed = enum_values(graph, subject_key, name, &used_by, &datatype_iri)?;
            Ok(Resolved::Scalar {
                datatype: xsd_datatype(local_name(&datatype_iri)),
                allowed: Some(allowed),
                unit: None,
            })
        }
        CharKind::SingleEntity => {
            let Some(datatype) = graph.meta_single(subject_key, "dataType", name)? else {
                return Err(OntographiaError::Validation(format!(
                    "samm-c:SingleEntity '{name}'{} has no samm:dataType",
                    used_by.clause()
                )));
            };
            entity_target(model, datatype, &used_by)
        }
        CharKind::Collection => {
            if let Some(element) = graph.char_single(subject_key, "elementCharacteristic", name)? {
                resolve_characteristic(graph, model, element, used_by, path)
            } else if let Some(datatype) = graph.meta_single(subject_key, "dataType", name)? {
                scalar_or_entity(model, datatype, &used_by)
            } else {
                Err(OntographiaError::Validation(format!(
                    "collection characteristic '{name}'{} has neither samm:dataType nor \
                     samm-c:elementCharacteristic",
                    used_by.clause()
                )))
            }
        }
        CharKind::Generic => {
            let Some(datatype) = graph.meta_single(subject_key, "dataType", name)? else {
                return Err(OntographiaError::Validation(format!(
                    "samm:Characteristic '{name}'{} has no samm:dataType",
                    used_by.clause()
                )));
            };
            scalar_or_entity(model, datatype, &used_by)
        }
        CharKind::Unsupported(what) => match used_by {
            UsedBy::Property(_) => Err(OntographiaError::Validation(format!(
                "{} uses characteristic '{what}' which is outside the supported subset",
                used_by.label()
            ))),
            UsedBy::Declaration(_) => Err(unsupported(name, what)),
        },
    }
}

/// An XSD/RDF `samm:dataType` of a characteristic, as a full IRI.
fn xsd_datatype_iri(
    graph: &Graph,
    subject_key: &str,
    char_name: &str,
    used_by: &UsedBy<'_>,
) -> Result<String> {
    let Some(datatype) = graph.meta_single(subject_key, "dataType", char_name)? else {
        return Err(OntographiaError::Validation(format!(
            "characteristic '{char_name}'{} has no samm:dataType",
            used_by.clause()
        )));
    };
    let Some(iri) = datatype.iri() else {
        return Err(OntographiaError::Validation(format!(
            "characteristic '{char_name}'{} has a non-IRI samm:dataType",
            used_by.clause()
        )));
    };
    if !is_datatype_iri(iri) {
        return Err(OntographiaError::Validation(format!(
            "characteristic '{char_name}'{} must declare an xsd/rdf datatype in samm:dataType, \
             found '{}'",
            used_by.clause(),
            local_name(iri)
        )));
    }
    Ok(iri.to_string())
}

/// A `samm:dataType` that is either a scalar datatype or a declared class.
fn scalar_or_entity(model: &Model, datatype: &Node, used_by: &UsedBy<'_>) -> Result<Resolved> {
    match datatype.iri() {
        Some(iri) if is_datatype_iri(iri) => Ok(Resolved::Scalar {
            datatype: xsd_datatype(local_name(iri)),
            allowed: None,
            unit: None,
        }),
        _ => entity_target(model, datatype, used_by),
    }
}

/// A `samm:dataType` that must be a declared `samm:Aspect`/`samm:Entity`.
fn entity_target(model: &Model, datatype: &Node, used_by: &UsedBy<'_>) -> Result<Resolved> {
    let Some(iri) = datatype.iri() else {
        return Err(OntographiaError::Validation(format!(
            "{} references entity '{}' that is not declared in the aspect model",
            used_by.label(),
            datatype.display()
        )));
    };
    if is_datatype_iri(iri) {
        return Err(OntographiaError::Validation(format!(
            "{} expects a samm:Entity in samm:dataType, found the xsd/rdf datatype '{}'",
            used_by.label(),
            local_name(iri)
        )));
    }
    if model.classes.contains_key(&key_of_iri(iri)) {
        Ok(Resolved::Entity {
            class_iri: iri.to_string(),
        })
    } else {
        Err(OntographiaError::Validation(format!(
            "{} references entity '{}' that is not declared in the aspect model",
            used_by.label(),
            local_name(iri)
        )))
    }
}

fn enum_values(
    graph: &Graph,
    subject_key: &str,
    char_name: &str,
    used_by: &UsedBy<'_>,
    datatype_iri: &str,
) -> Result<Vec<serde_json::Value>> {
    let Some(head) = graph.char_single(subject_key, "values", char_name)? else {
        return Err(OntographiaError::Validation(format!(
            "samm-c:Enumeration '{char_name}'{} has no samm-c:values",
            used_by.clause()
        )));
    };
    let owner = format!("samm-c:values of '{char_name}'");
    let items = collection_items(graph, head, &owner)?;
    items
        .iter()
        .map(|item| {
            // COM cannot hold language tags: equal lexical values with
            // different tags would look like duplicates, so a tagged value
            // is rejected instead of silently losing its tag.
            if let Node::Literal { datatype, .. } = item {
                if datatype == RDF_LANGSTRING {
                    return Err(unsupported(
                        char_name,
                        "language-tagged (rdf:langString) value in samm-c:values",
                    ));
                }
            }
            literal_json(item, datatype_iri, &owner)
        })
        .collect()
}

/// One enumeration value as JSON: numbers and booleans keep their type, every
/// other value stays a string.
fn literal_json(node: &Node, fallback_datatype: &str, owner: &str) -> Result<serde_json::Value> {
    let Node::Literal { value, datatype } = node else {
        return Err(OntographiaError::Validation(format!(
            "{owner} contains a non-literal value"
        )));
    };
    let effective = if is_datatype_iri(datatype) {
        datatype.as_str()
    } else {
        fallback_datatype
    };
    let invalid = |expected: &str| {
        OntographiaError::Validation(format!(
            "{owner} has the value '{value}' which is not a valid {expected}"
        ))
    };
    match xsd_datatype(local_name(effective)) {
        Datatype::Integer => value
            .parse::<i64>()
            .map(|n| serde_json::json!(n))
            .map_err(|_| invalid("integer")),
        Datatype::Float => value
            .parse::<f64>()
            .map(|n| serde_json::json!(n))
            .map_err(|_| invalid("number")),
        Datatype::Boolean => match value.as_str() {
            "true" => Ok(serde_json::json!(true)),
            "false" => Ok(serde_json::json!(false)),
            _ => Err(invalid("boolean")),
        },
        _ => Ok(serde_json::json!(value)),
    }
}
