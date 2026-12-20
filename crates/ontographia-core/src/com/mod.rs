use crate::error::{OntographiaError, Result};
use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

/// Canonical Ontology Model — internal IR shared by all adapters and the query pipeline.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CanonicalOntology {
    pub classes: Vec<ClassDef>,
    pub relationships: Vec<RelDef>,
    pub properties: Vec<PropertyDef>,
    #[serde(default)]
    pub constraints: Vec<Constraint>,
    #[serde(default)]
    pub namespaces: NamespaceMap,
    #[serde(default)]
    pub source: SourceMetadata,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClassDef {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub iri: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub super_classes: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub irdi: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exact_mappings: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RelDef {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub iri: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_class: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to_class: Option<String>,
    #[serde(default)]
    pub direction: RelDirection,
    /// Datatype properties carried by the relationship itself (issue #190).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub properties: Vec<RelPropertyDef>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RelPropertyDef {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub iri: Option<String>,
    pub datatype: Datatype,
    #[serde(default)]
    pub required: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum RelDirection {
    #[default]
    Out,
    In,
    Both,
}

/// Unit metadata carried on a property without performing unit conversion
/// inside `ontographia-core`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct UnitMetadata {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub qudt_uri: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ucum_code: Option<String>,
}

impl UnitMetadata {
    pub fn is_empty(&self) -> bool {
        self.qudt_uri.is_none() && self.ucum_code.is_none()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PropertyDef {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub iri: Option<String>,
    pub owner_class: String,
    pub datatype: Datatype,
    #[serde(default)]
    pub required: bool,
    #[serde(default)]
    pub unique: bool,
    #[serde(default)]
    pub identifier: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<UnitMetadata>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub irdi: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exact_mappings: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Datatype {
    String,
    Integer,
    Float,
    Boolean,
    Date,
    DateTime,
    Iri,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Constraint {
    pub kind: ConstraintKind,
    pub target_class: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub property: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<serde_json::Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConstraintKind {
    MinCount,
    MaxCount,
    Datatype,
    Pattern,
    In,
}

pub type NamespaceMap = IndexMap<String, String>;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct SourceMetadata {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uri: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
}

impl CanonicalOntology {
    pub fn class_names(&self) -> Vec<&str> {
        self.classes.iter().map(|c| c.name.as_str()).collect()
    }

    pub fn relationship_names(&self) -> Vec<&str> {
        self.relationships.iter().map(|r| r.name.as_str()).collect()
    }

    pub fn properties_for_class(&self, class_name: &str) -> Vec<&PropertyDef> {
        let ancestors = self.ancestor_classes(class_name);
        self.properties
            .iter()
            .filter(|p| ancestors.iter().any(|c| c == &p.owner_class))
            .collect()
    }

    pub fn expand_class(&self, class_name: &str) -> Vec<String> {
        let mut result = vec![class_name.to_string()];
        let mut queue = vec![class_name.to_string()];
        while let Some(current) = queue.pop() {
            for class in &self.classes {
                if class.super_classes.contains(&current) && !result.contains(&class.name) {
                    result.push(class.name.clone());
                    queue.push(class.name.clone());
                }
            }
        }
        result
    }

    pub fn ancestor_classes(&self, class_name: &str) -> Vec<String> {
        let mut result = vec![class_name.to_string()];
        let mut queue = vec![class_name.to_string()];
        while let Some(current) = queue.pop() {
            if let Some(class) = self.classes.iter().find(|c| c.name == current) {
                for parent in &class.super_classes {
                    if !result.contains(parent) {
                        result.push(parent.clone());
                        queue.push(parent.clone());
                    }
                }
            }
        }
        result
    }

    pub fn resolve_class(&self, name: &str) -> Option<&ClassDef> {
        self.classes.iter().find(|c| c.name == name)
    }

    pub fn resolve_relationship(&self, name: &str) -> Option<&RelDef> {
        self.relationships.iter().find(|r| r.name == name)
    }

    /// Resolve a property declared on a relationship itself (issue #190).
    pub fn resolve_relationship_property(
        &self,
        rel_name: &str,
        property_name: &str,
    ) -> Option<&RelPropertyDef> {
        self.resolve_relationship(rel_name)?
            .properties
            .iter()
            .find(|p| p.name == property_name)
    }

    pub fn resolve_property(&self, class_name: &str, property_name: &str) -> Option<&PropertyDef> {
        let ancestors = self.ancestor_classes(class_name);
        self.properties
            .iter()
            .find(|p| p.name == property_name && ancestors.iter().any(|c| c == &p.owner_class))
    }

    pub fn is_subclass_of(&self, child: &str, parent: &str) -> bool {
        self.ancestor_classes(child).iter().any(|c| c == parent)
    }

    /// Load-time structural check: class names, relationship names,
    /// (`owner_class`, property name) pairs and property names within one
    /// relationship are unique, and every class reference (`from_class`,
    /// `to_class`, `owner_class`, `super_classes`) resolves to a declared
    /// class. Returns a single validation error naming every offender, so one
    /// malformed ontology reports all of its problems.
    pub fn validate_structure(&self) -> Result<()> {
        let mut errors: Vec<String> = Vec::new();

        let mut declared: HashSet<&str> = HashSet::new();
        for class in &self.classes {
            if !declared.insert(class.name.as_str()) {
                errors.push(format!("duplicate class name '{}'", class.name));
            }
        }

        let mut relationship_names: HashSet<&str> = HashSet::new();
        for rel in &self.relationships {
            if !relationship_names.insert(rel.name.as_str()) {
                errors.push(format!("duplicate relationship name '{}'", rel.name));
            }
            let mut rel_prop_names: HashSet<&str> = HashSet::new();
            for prop in &rel.properties {
                if !rel_prop_names.insert(prop.name.as_str()) {
                    errors.push(format!(
                        "duplicate property '{}' on relationship '{}'",
                        prop.name, rel.name
                    ));
                }
            }
            if let Some(from) = &rel.from_class {
                if !declared.contains(from.as_str()) {
                    errors.push(format!(
                        "undeclared class '{}' in from_class of relationship '{}'",
                        from, rel.name
                    ));
                }
            }
            if let Some(to) = &rel.to_class {
                if !declared.contains(to.as_str()) {
                    errors.push(format!(
                        "undeclared class '{}' in to_class of relationship '{}'",
                        to, rel.name
                    ));
                }
            }
        }

        let mut owned: HashSet<(&str, &str)> = HashSet::new();
        for prop in &self.properties {
            if !declared.contains(prop.owner_class.as_str()) {
                errors.push(format!(
                    "undeclared class '{}' in owner_class of property '{}'",
                    prop.owner_class, prop.name
                ));
            }
            if !owned.insert((prop.owner_class.as_str(), prop.name.as_str())) {
                errors.push(format!(
                    "duplicate property '{}' on class '{}'",
                    prop.name, prop.owner_class
                ));
            }
        }

        for class in &self.classes {
            for parent in &class.super_classes {
                if !declared.contains(parent.as_str()) {
                    errors.push(format!(
                        "undeclared class '{}' in super_classes of class '{}'",
                        parent, class.name
                    ));
                }
            }
            if let Some(irdi) = &class.irdi {
                if !is_non_empty_token(irdi) {
                    errors.push(format!("invalid irdi '{}' on class '{}'", irdi, class.name));
                }
            }
            for mapping in &class.exact_mappings {
                if !is_non_empty_token(mapping) {
                    errors.push(format!(
                        "invalid exact_mapping '{}' on class '{}'",
                        mapping, class.name
                    ));
                }
            }
        }

        for prop in &self.properties {
            if let Some(irdi) = &prop.irdi {
                if !is_non_empty_token(irdi) {
                    errors.push(format!(
                        "invalid irdi '{}' on property '{}.{}'",
                        irdi, prop.owner_class, prop.name
                    ));
                }
            }
            for mapping in &prop.exact_mappings {
                if !is_non_empty_token(mapping) {
                    errors.push(format!(
                        "invalid exact_mapping '{}' on property '{}.{}'",
                        mapping, prop.owner_class, prop.name
                    ));
                }
            }
            if let Some(unit) = &prop.unit {
                if let Some(qudt) = &unit.qudt_uri {
                    if !is_non_empty_token(qudt) {
                        errors.push(format!(
                            "invalid qudt_uri '{}' on property '{}.{}'",
                            qudt, prop.owner_class, prop.name
                        ));
                    }
                }
                if let Some(ucum) = &unit.ucum_code {
                    if !is_non_empty_token(ucum) {
                        errors.push(format!(
                            "invalid ucum_code '{}' on property '{}.{}'",
                            ucum, prop.owner_class, prop.name
                        ));
                    }
                }
            }
        }

        if errors.is_empty() {
            Ok(())
        } else {
            Err(OntographiaError::Validation(errors.join("; ")))
        }
    }
}

fn is_non_empty_token(value: &str) -> bool {
    !value.is_empty() && !value.chars().any(char::is_whitespace)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> CanonicalOntology {
        CanonicalOntology {
            classes: vec![
                ClassDef {
                    name: "Person".into(),
                    iri: None,
                    super_classes: vec![],
                    description: None,
                    irdi: None,
                    exact_mappings: vec![],
                },
                ClassDef {
                    name: "Employee".into(),
                    iri: None,
                    super_classes: vec!["Person".into()],
                    description: None,
                    irdi: None,
                    exact_mappings: vec![],
                },
            ],
            relationships: vec![RelDef {
                name: "knows".into(),
                iri: None,
                from_class: Some("Person".into()),
                to_class: Some("Person".into()),
                direction: RelDirection::Out,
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
            namespaces: IndexMap::new(),
            source: SourceMetadata::default(),
        }
    }

    #[test]
    fn expand_class_includes_subclasses() {
        let ont = sample();
        let expanded = ont.expand_class("Person");
        assert!(expanded.contains(&"Person".to_string()));
        assert!(expanded.contains(&"Employee".to_string()));
    }

    #[test]
    fn resolve_property_via_inheritance() {
        let ont = sample();
        assert!(ont.resolve_property("Employee", "age").is_some());
    }

    #[test]
    fn is_subclass_of_terminates_on_cyclic_inheritance() {
        let ont = CanonicalOntology {
            classes: vec![
                ClassDef {
                    name: "A".into(),
                    iri: None,
                    super_classes: vec!["B".into()],
                    description: None,
                    irdi: None,
                    exact_mappings: vec![],
                },
                ClassDef {
                    name: "B".into(),
                    iri: None,
                    super_classes: vec!["A".into()],
                    description: None,
                    irdi: None,
                    exact_mappings: vec![],
                },
                ClassDef {
                    name: "C".into(),
                    iri: None,
                    super_classes: vec![],
                    description: None,
                    irdi: None,
                    exact_mappings: vec![],
                },
            ],
            relationships: vec![],
            properties: vec![],
            constraints: vec![],
            namespaces: IndexMap::new(),
            source: SourceMetadata::default(),
        };
        assert!(ont.is_subclass_of("A", "B"));
        assert!(ont.is_subclass_of("B", "A"));
        assert!(!ont.is_subclass_of("A", "C"));
    }

    #[test]
    fn validate_structure_accepts_consistent_ontology() {
        sample().validate_structure().unwrap();
    }

    #[test]
    fn validate_structure_rejects_duplicate_class_name() {
        let mut ont = sample();
        ont.classes.push(ClassDef {
            name: "Person".into(),
            iri: None,
            super_classes: vec![],
            description: None,
            irdi: None,
            exact_mappings: vec![],
        });
        let err = ont.validate_structure().unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("duplicate class name 'Person'"), "{msg}");
    }

    #[test]
    fn validate_structure_rejects_duplicate_relationship_name() {
        let mut ont = sample();
        ont.relationships.push(RelDef {
            name: "knows".into(),
            iri: None,
            from_class: Some("Employee".into()),
            to_class: Some("Person".into()),
            direction: RelDirection::Out,
            properties: vec![],
        });
        let err = ont.validate_structure().unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("duplicate relationship name 'knows'"), "{msg}");
    }

    #[test]
    fn validate_structure_rejects_duplicate_property_on_one_relationship() {
        let mut ont = sample();
        ont.relationships[0].properties = vec![
            RelPropertyDef {
                name: "since".into(),
                iri: None,
                datatype: Datatype::Date,
                required: false,
            },
            RelPropertyDef {
                name: "since".into(),
                iri: None,
                datatype: Datatype::Date,
                required: false,
            },
        ];
        let err = ont.validate_structure().unwrap_err();
        let msg = err.to_string();
        assert!(
            msg.contains("duplicate property 'since' on relationship 'knows'"),
            "{msg}"
        );
    }

    #[test]
    fn resolve_relationship_property_finds_declared_property() {
        let mut ont = sample();
        ont.relationships[0].properties = vec![RelPropertyDef {
            name: "asserting_source".into(),
            iri: None,
            datatype: Datatype::Iri,
            required: true,
        }];
        assert!(ont
            .resolve_relationship_property("knows", "asserting_source")
            .is_some());
        let resolved = ont
            .resolve_relationship_property("knows", "asserting_source")
            .unwrap();
        assert_eq!(resolved.datatype, Datatype::Iri);
        assert!(resolved.required);
        assert!(ont.resolve_relationship_property("knows", "nope").is_none());
        assert!(ont
            .resolve_relationship_property("ghost", "since")
            .is_none());
    }

    #[test]
    fn serialized_com_omits_empty_relationship_properties() {
        // COM JSON for an ontology without relationship properties stays
        // byte-identical (skip_serializing_if on RelDef.properties).
        let ont = sample();
        let value = serde_json::to_value(&ont).unwrap();
        assert!(
            value["relationships"][0]
                .as_object()
                .unwrap()
                .get("properties")
                .is_none(),
            "{value}"
        );
    }

    #[test]
    fn validate_structure_rejects_duplicate_property_on_same_class() {
        let mut ont = sample();
        ont.properties.push(PropertyDef {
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
        });
        let err = ont.validate_structure().unwrap_err();
        let msg = err.to_string();
        assert!(
            msg.contains("duplicate property 'age' on class 'Person'"),
            "{msg}"
        );
    }

    #[test]
    fn validate_structure_rejects_undeclared_relationship_classes() {
        let mut ont = sample();
        ont.relationships[0].from_class = Some("Ghost".into());
        ont.relationships[0].to_class = Some("Wraith".into());
        let err = ont.validate_structure().unwrap_err();
        let msg = err.to_string();
        assert!(
            msg.contains("undeclared class 'Ghost' in from_class of relationship 'knows'"),
            "{msg}"
        );
        assert!(
            msg.contains("undeclared class 'Wraith' in to_class of relationship 'knows'"),
            "{msg}"
        );
    }

    #[test]
    fn validate_structure_rejects_undeclared_owner_class() {
        let mut ont = sample();
        ont.properties[0].owner_class = "Ghost".into();
        let err = ont.validate_structure().unwrap_err();
        let msg = err.to_string();
        assert!(
            msg.contains("undeclared class 'Ghost' in owner_class of property 'name'"),
            "{msg}"
        );
    }

    #[test]
    fn validate_structure_rejects_undeclared_super_class() {
        let mut ont = sample();
        ont.classes[1].super_classes.push("Ghost".into());
        let err = ont.validate_structure().unwrap_err();
        let msg = err.to_string();
        assert!(
            msg.contains("undeclared class 'Ghost' in super_classes of class 'Employee'"),
            "{msg}"
        );
    }

    #[test]
    fn validate_structure_reports_every_offender_at_once() {
        let mut ont = sample();
        ont.relationships.push(RelDef {
            name: "knows".into(),
            iri: None,
            from_class: Some("Person".into()),
            to_class: Some("Ghost".into()),
            direction: RelDirection::Out,
            properties: vec![],
        });
        let err = ont.validate_structure().unwrap_err();
        let msg = err.to_string();
        assert!(
            msg.contains("undeclared class 'Ghost' in to_class of relationship 'knows'")
                && msg.contains("duplicate relationship name 'knows'"),
            "{msg}"
        );
    }
}
