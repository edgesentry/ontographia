use ontographia_core::com::{
    CanonicalOntology, ClassDef, PropertyDef, RelDef, RelDirection, SourceMetadata, UnitMetadata,
};
use ontographia_core::error::{OntographiaError, Result};

use crate::registry::OntologyAdapter;

use super::rel_properties::{
    convert_rel_properties, linkml_range_to_datatype, merge_rel_properties,
};
use super::schema::LinkMlSchema;

pub struct LinkMlAdapter;

impl OntologyAdapter for LinkMlAdapter {
    fn name(&self) -> &'static str {
        "linkml"
    }

    fn detect(source: &[u8], path_hint: Option<&str>) -> bool {
        if path_hint.is_some_and(|p| p.ends_with(".linkml.yaml") || p.ends_with(".linkml.yml")) {
            return true;
        }
        let text = String::from_utf8_lossy(source);
        text.contains("linkml_version:") || (text.contains("classes:") && text.contains("slots:"))
    }

    fn parse(source: &[u8]) -> Result<CanonicalOntology> {
        let schema: LinkMlSchema = serde_yaml::from_slice(source)?;
        let mut classes = Vec::new();
        let mut properties = Vec::new();
        let mut relationships = Vec::new();
        let default_range = schema.default_range.as_deref();

        // Fail closed if any declared slot carries `relationship_properties`
        // without a declared-class range (even if not yet attached to a class).
        for (slot_name, slot) in &schema.slots {
            if let Some(rel_props) = &slot.annotations.relationship_properties {
                match &slot.range {
                    Some(range) if schema.classes.0.contains_key(range) => {
                        // Validate property definitions even if the slot is unused.
                        let _ = convert_rel_properties(slot_name, &rel_props.0, default_range)?;
                    }
                    Some(range) => {
                        return Err(OntographiaError::Validation(format!(
                            "slot '{slot_name}' declares relationship_properties, \
                             but its range '{range}' is not a declared class"
                        )));
                    }
                    None => {
                        return Err(OntographiaError::Validation(format!(
                            "slot '{slot_name}' declares relationship_properties, \
                             but has no class range"
                        )));
                    }
                }
            }
        }

        // Fail closed if any `slot_usage` entry declares `relationship_properties`
        // on a slot without a declared-class range or with invalid property fields.
        for class in schema.classes.0.values() {
            if let Some(slot_usage) = &class.slot_usage {
                for (slot_name, usage) in slot_usage {
                    if let Some(rel_props) = usage
                        .as_ref()
                        .and_then(|u| u.annotations.relationship_properties.as_ref())
                    {
                        match schema.slots.get(slot_name).and_then(|s| s.range.as_ref()) {
                            Some(range) if schema.classes.0.contains_key(range) => {
                                let _ =
                                    convert_rel_properties(slot_name, &rel_props.0, default_range)?;
                            }
                            Some(range) => {
                                return Err(OntographiaError::Validation(format!(
                                    "slot '{slot_name}' declares relationship_properties, \
                                     but its range '{range}' is not a declared class"
                                )));
                            }
                            None => {
                                return Err(OntographiaError::Validation(format!(
                                    "slot '{slot_name}' declares relationship_properties, \
                                     but has no class range"
                                )));
                            }
                        }
                    }
                }
            }
        }

        for (name, class) in &schema.classes.0 {
            classes.push(ClassDef {
                name: name.clone(),
                iri: schema.prefixes.get("linkml").map(|_| name.clone()),
                super_classes: class.is_a.clone().into_iter().collect(),
                description: class.description.clone(),
                irdi: class.annotations.irdi.clone(),
                exact_mappings: class.exact_mappings.clone(),
            });

            for slot_name in &class.slots {
                if let Some(slot) = schema.slots.get(slot_name) {
                    if let Some(range) = &slot.range {
                        if schema.classes.0.contains_key(range) {
                            let slot_rel_props = slot.annotations.relationship_properties.as_ref();
                            let usage_rel_props = class
                                .slot_usage
                                .as_ref()
                                .and_then(|m| m.get(slot_name))
                                .and_then(|u| u.as_ref())
                                .and_then(|u| u.annotations.relationship_properties.as_ref());
                            let merged =
                                merge_rel_properties(slot_name, slot_rel_props, usage_rel_props)?;
                            let rel_props =
                                convert_rel_properties(slot_name, &merged, default_range)?;
                            relationships.push(RelDef {
                                name: slot_name.clone(),
                                iri: slot.slot_uri.clone(),
                                from_class: Some(name.clone()),
                                to_class: Some(range.clone()),
                                direction: RelDirection::Out,
                                properties: rel_props,
                            });
                        } else {
                            let usage = class
                                .slot_usage
                                .as_ref()
                                .and_then(|m| m.get(slot_name))
                                .and_then(|u| u.as_ref());
                            let effective_identifier = usage
                                .and_then(|u| u.identifier)
                                .or(slot.identifier)
                                .unwrap_or(false);
                            let effective_key =
                                usage.and_then(|u| u.key).or(slot.key).unwrap_or(false);
                            let identifier = effective_identifier || effective_key;
                            let unique = identifier;
                            let qudt_uri = slot
                                .unit
                                .as_ref()
                                .and_then(|u| u.annotations.qudt_uri.clone())
                                .or_else(|| slot.annotations.qudt_uri.clone());
                            let ucum_code = slot.unit.as_ref().and_then(|u| u.ucum_code.clone());
                            let unit = if qudt_uri.is_some() || ucum_code.is_some() {
                                Some(UnitMetadata {
                                    qudt_uri,
                                    ucum_code,
                                })
                            } else {
                                None
                            };
                            properties.push(PropertyDef {
                                name: slot_name.clone(),
                                iri: slot.slot_uri.clone(),
                                owner_class: name.clone(),
                                datatype: linkml_range_to_datatype(range),
                                required: slot.required.unwrap_or(false),
                                unique,
                                identifier,
                                unit,
                                irdi: slot.annotations.irdi.clone(),
                                exact_mappings: slot.exact_mappings.clone(),
                            });
                        }
                    }
                }
            }
        }

        Ok(CanonicalOntology {
            classes,
            relationships,
            properties,
            constraints: vec![],
            namespaces: schema.prefixes,
            source: SourceMetadata {
                format: Some("linkml".into()),
                uri: schema.id,
                version: schema.name,
            },
        })
    }

    fn supported_extensions() -> &'static [&'static str] {
        &[".linkml.yaml", ".linkml.yml"]
    }
}
