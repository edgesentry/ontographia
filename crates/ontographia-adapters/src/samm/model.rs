//! Classified model: the declared classes, properties and characteristics of
//! the aspect model, collected from the parsed graph.

use indexmap::IndexMap;
use ontographia_core::com::Datatype;
use ontographia_core::error::{OntographiaError, Result};

use super::graph::{Graph, Node, RDF_TYPE};
use super::{samm_char_local, samm_meta_local, unsupported};

/// One declared class (`samm:Aspect` or `samm:Entity`): both map to a COM
/// class, so only the declaration IRI is kept.
pub(super) struct ClassInfo {
    pub(super) iri: String,
}

pub(super) struct PropEntry {
    /// Local name of the property IRI, used in COM and error messages.
    pub(super) name: String,
    pub(super) characteristic: Option<Node>,
    /// `samm:optional true` on the declaration (fallback when the
    /// property-list item does not set it).
    pub(super) optional: bool,
}

pub(super) struct CharEntry {
    /// Display name used in error messages.
    pub(super) name: String,
    pub(super) kind: CharKind,
}

#[derive(Clone, PartialEq)]
pub(super) enum CharKind {
    /// Standard characteristic with a fixed scalar datatype.
    FixedScalar(Datatype),
    /// `samm-c:UnitReference` — IRI scalar with optional `samm-c:unit` metadata.
    UnitReference,
    /// `samm-c:Code` — datatype from its `samm:dataType`.
    Code,
    /// `samm-c:Enumeration` / `samm-c:State` — allowed values.
    Enumeration,
    /// `samm-c:SingleEntity` — `samm:dataType` must be a declared class.
    SingleEntity,
    /// `samm-c:Collection` / `List` / `Set` / `SortedSet` — element via
    /// `samm-c:elementCharacteristic` or `samm:dataType`.
    Collection,
    /// Custom `a samm:Characteristic` — scalar or entity via `samm:dataType`.
    Generic,
    /// A term this adapter does not map (`samm-c:Either`, `samm-c:Trait`, …
    /// or an unknown samm-c term); fails load when a property uses it, and
    /// when the declaration validation pass checks it even unused.
    Unsupported(String),
}

/// Kind of a standard characteristic namespace term.
pub(super) fn standard_kind(local: &str) -> CharKind {
    match local {
        "Text" | "Locale" | "Language" => CharKind::FixedScalar(Datatype::String),
        "Boolean" => CharKind::FixedScalar(Datatype::Boolean),
        "Timestamp" => CharKind::FixedScalar(Datatype::DateTime),
        "UnitReference" => CharKind::UnitReference,
        "Code" => CharKind::Code,
        "Enumeration" | "State" => CharKind::Enumeration,
        "SingleEntity" => CharKind::SingleEntity,
        "Collection" | "List" | "Set" | "SortedSet" => CharKind::Collection,
        _ => CharKind::Unsupported(format!("samm-c:{local}")),
    }
}

#[derive(Default)]
pub(super) struct Model {
    /// Keyed by subject key; `ClassInfo::iri` is the declaration IRI.
    pub(super) classes: IndexMap<String, ClassInfo>,
    pub(super) properties: IndexMap<String, PropEntry>,
    pub(super) characteristics: IndexMap<String, CharEntry>,
}

pub(super) fn classify(graph: &Graph) -> Result<Model> {
    // Every rdf:type object per subject, in first-appearance order: one
    // declaration may carry several types, written in one `a` list or
    // split across statements, and the merged meaning must not depend
    // on the order of those triples.
    let mut declared_types: IndexMap<String, (Node, Vec<&str>)> = IndexMap::new();
    for triple in &graph.triples {
        if triple.predicate == RDF_TYPE {
            let Some(type_iri) = triple.object.iri() else {
                continue;
            };
            declared_types
                .entry(triple.subject.key())
                .or_insert_with(|| (triple.subject.clone(), Vec::new()))
                .1
                .push(type_iri);
        } else if samm_meta_local(&triple.predicate) == Some("extends") {
            return Err(unsupported(triple.subject.display(), "samm:extends"));
        }
    }

    let mut model = Model::default();
    for (subject_key, (subject, type_iris)) in &declared_types {
        let name = subject.display().to_string();
        let mut class_type: Option<&str> = None;
        let mut is_property = false;
        let mut generic_characteristic = false;
        // (declared term, kind) of every specific characteristic type.
        let mut specific: Vec<(&str, CharKind)> = Vec::new();
        for type_iri in type_iris {
            if let Some(local) = samm_meta_local(type_iri) {
                match local {
                    "Aspect" | "Entity" => {
                        if class_type.is_none() {
                            class_type = Some(local);
                        }
                    }
                    "Property" => is_property = true,
                    "Characteristic" => generic_characteristic = true,
                    "AbstractEntity" | "Event" => {
                        return Err(unsupported(&name, &format!("samm:{local}")));
                    }
                    // Operations are skipped by design; other meta-model
                    // terms (samm:Unit, …) are non-structural.
                    _ => {}
                }
            } else if let Some(local) = samm_char_local(type_iri) {
                specific.push((local, standard_kind(local)));
            }
        }

        if let Some(local) = class_type {
            let Some(iri) = subject.iri() else {
                return Err(OntographiaError::Validation(format!(
                    "samm:{local} declarations must be named IRIs, found the blank node '{name}'"
                )));
            };
            model.classes.insert(
                subject_key.clone(),
                ClassInfo {
                    iri: iri.to_string(),
                },
            );
        }
        if is_property {
            model
                .properties
                .entry(subject_key.clone())
                .or_insert_with(|| PropEntry {
                    name: name.clone(),
                    characteristic: None,
                    optional: false,
                });
        }
        if generic_characteristic || !specific.is_empty() {
            // Merge rule: a specific standard kind beats the generic
            // samm:Characteristic; two different specific kinds are an
            // ambiguous declaration, not an order-dependent pick.
            let kind = if specific.is_empty() {
                CharKind::Generic
            } else if specific.iter().all(|(_, k)| *k == specific[0].1) {
                specific[0].1.clone()
            } else {
                let declared = specific
                    .iter()
                    .map(|(local, _)| format!("'samm-c:{local}'"))
                    .collect::<Vec<_>>()
                    .join(", ");
                return Err(OntographiaError::Validation(format!(
                    "'{name}' declares the conflicting characteristic types {declared}"
                )));
            };
            model.characteristics.insert(
                subject_key.clone(),
                CharEntry {
                    name: name.clone(),
                    kind,
                },
            );
        }
    }

    // Property declarations: their characteristic and optional flag.
    let keys: Vec<String> = model.properties.keys().cloned().collect();
    for key in keys {
        let name = model.properties[&key].name.clone();
        let characteristic = graph
            .meta_single(&key, "characteristic", &name)
            .map(|o| o.cloned())?;
        let optional = matches!(
            graph.meta_single(&key, "optional", &name)?,
            Some(Node::Literal { value, .. }) if value == "true"
        );
        let entry = model.properties.get_mut(&key).expect("key collected above");
        entry.characteristic = characteristic;
        entry.optional = optional;
    }

    // `samm-c:defaultValue` on a characteristic is outside the supported
    // subset (COM has no default-value field): instead of dropping it
    // silently, fail load naming the characteristic.
    for (key, entry) in &model.characteristics {
        if graph
            .char_single(key, "defaultValue", &entry.name)?
            .is_some()
        {
            return Err(unsupported(&entry.name, "samm-c:defaultValue"));
        }
    }

    Ok(model)
}
