//! COM assembly: classes, properties, allowed-values constraints and
//! relationships from the classified model, including deterministic
//! relationship naming for shared properties.

use indexmap::IndexMap;
use ontographia_core::com::{
    CanonicalOntology, ClassDef, Constraint, ConstraintKind, PropertyDef, RelDef, RelDirection,
    SourceMetadata,
};
use ontographia_core::error::{OntographiaError, Result};
use std::collections::HashSet;

use super::graph::{collection_items, Graph, Node};
use super::model::Model;
use super::resolve::{resolve_characteristic, validate_declarations, Resolved, UsedBy};
use super::{key_of_iri, local_name, unsupported};

pub(super) fn build_ontology(graph: &Graph, model: &Model) -> Result<CanonicalOntology> {
    if model.classes.is_empty() {
        return Err(OntographiaError::Validation(
            "SAMM aspect model declares no samm:Aspect or samm:Entity (0 classes)".into(),
        ));
    }

    // Every declared property and characteristic must resolve — including
    // the ones used only by operations or unused — before anything is
    // assembled, so no declaration can be dropped silently.
    validate_declarations(graph, model)?;

    let mut classes: Vec<ClassDef> = Vec::new();
    let mut properties: Vec<PropertyDef> = Vec::new();
    let mut constraints: Vec<Constraint> = Vec::new();
    // (property IRI, source class IRI, target class IRI) in declaration
    // order; turned into relationships below.
    let mut entity_uses: Vec<(String, String, String)> = Vec::new();

    for (class_key, info) in &model.classes {
        let class_name = local_name(&info.iri).to_string();

        if let Some(head) = graph.meta_single(class_key, "events", &class_name)? {
            let owner = format!("samm:events of '{class_name}'");
            if !collection_items(graph, head, &owner)?.is_empty() {
                return Err(unsupported(&class_name, "samm:events"));
            }
        }

        classes.push(ClassDef {
            name: class_name.clone(),
            iri: Some(info.iri.clone()),
            super_classes: vec![],
            description: None,
            irdi: None,
            exact_mappings: vec![],
        });

        let Some(head) = graph.meta_single(class_key, "properties", &class_name)? else {
            // No samm:properties: the class simply has no members.
            continue;
        };
        let owner = format!("samm:properties of '{class_name}'");
        for item in collection_items(graph, head, &owner)? {
            let (prop_iri, item_optional) = match item {
                Node::Iri(iri) => (iri.clone(), false),
                Node::Blank(_) => {
                    let item_key = item.key();
                    let Some(prop) = graph.meta_single(&item_key, "property", &class_name)? else {
                        return Err(OntographiaError::Validation(format!(
                            "{owner} contains a blank node without samm:property"
                        )));
                    };
                    let Some(prop_iri) = prop.iri() else {
                        return Err(OntographiaError::Validation(format!(
                            "{owner} must reference a named samm:Property"
                        )));
                    };
                    let optional = matches!(
                        graph.meta_single(&item_key, "optional", &class_name)?,
                        Some(Node::Literal { value, .. }) if value == "true"
                    );
                    (prop_iri.to_string(), optional)
                }
                Node::Literal { .. } => {
                    return Err(OntographiaError::Validation(format!(
                        "{owner} contains a literal item"
                    )));
                }
            };

            let prop_key = key_of_iri(&prop_iri);
            let Some(entry) = model.properties.get(&prop_key) else {
                return Err(OntographiaError::Validation(format!(
                    "{owner} lists '{}' which is not a declared samm:Property",
                    local_name(&prop_iri)
                )));
            };
            let prop_name = entry.name.clone();
            let Some(characteristic) = &entry.characteristic else {
                return Err(OntographiaError::Validation(format!(
                    "samm:Property '{prop_name}' has no samm:characteristic"
                )));
            };

            let mut path = Vec::new();
            let resolved = resolve_characteristic(
                graph,
                model,
                characteristic,
                UsedBy::Property(&prop_name),
                &mut path,
            )?;
            match resolved {
                Resolved::Scalar {
                    datatype,
                    allowed,
                    unit,
                } => {
                    properties.push(PropertyDef {
                        name: prop_name.clone(),
                        iri: Some(prop_iri.clone()),
                        owner_class: class_name.clone(),
                        datatype,
                        // The item's samm:optional wins over the declaration's.
                        required: !(item_optional || entry.optional),
                        unique: false,
                        identifier: false,
                        unit,
                        irdi: None,
                        exact_mappings: vec![],
                    });
                    if let Some(values) = allowed {
                        constraints.push(Constraint {
                            kind: ConstraintKind::In,
                            target_class: class_name.clone(),
                            property: Some(prop_name.clone()),
                            value: Some(serde_json::Value::Array(values)),
                        });
                    }
                }
                Resolved::Entity { class_iri } => {
                    entity_uses.push((prop_iri, info.iri.clone(), class_iri));
                }
            }
        }
    }

    // One relationship per (property, source class), with names allocated
    // deterministically across the full set of entity-valued properties:
    // single-use base names are reserved first, then every shared-property
    // use takes '{property}_{source class}' — appending '_2', '_3', …
    // while that candidate is already taken, in declaration order. See the
    // module documentation.
    let mut use_count: IndexMap<String, usize> = IndexMap::new();
    for (prop_iri, _, _) in &entity_uses {
        *use_count.entry(prop_iri.clone()).or_insert(0) += 1;
    }
    let mut taken: HashSet<String> = HashSet::new();
    for (prop_iri, _, _) in &entity_uses {
        if use_count.get(prop_iri) == Some(&1) {
            taken.insert(local_name(prop_iri).to_string());
        }
    }
    let mut relationships = Vec::new();
    for (prop_iri, class_iri, entity_iri) in entity_uses {
        let prop_name = local_name(&prop_iri);
        let name = if use_count.get(&prop_iri) == Some(&1) {
            prop_name.to_string()
        } else {
            let base = format!("{}_{}", prop_name, local_name(&class_iri));
            let mut candidate = base.clone();
            let mut suffix = 2;
            while taken.contains(&candidate) {
                candidate = format!("{base}_{suffix}");
                suffix += 1;
            }
            candidate
        };
        taken.insert(name.clone());
        relationships.push(RelDef {
            name,
            iri: Some(prop_iri),
            from_class: Some(local_name(&class_iri).to_string()),
            to_class: Some(local_name(&entity_iri).to_string()),
            direction: RelDirection::Out,
            properties: vec![],
        });
    }

    Ok(CanonicalOntology {
        classes,
        relationships,
        properties,
        constraints,
        namespaces: IndexMap::new(),
        source: SourceMetadata {
            format: Some("samm".into()),
            uri: None,
            version: None,
        },
    })
}
