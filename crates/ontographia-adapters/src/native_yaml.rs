use indexmap::IndexMap;
use ontographia_core::com::{
    CanonicalOntology, ClassDef, Datatype, PropertyDef, RelDef, RelDirection, RelPropertyDef,
    SourceMetadata,
};
use ontographia_core::error::{OntographiaError, Result};
use serde::Deserialize;

use crate::registry::OntologyAdapter;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct NativeOntology {
    #[serde(default)]
    namespaces: IndexMap<String, String>,
    classes: Vec<NativeClass>,
    #[serde(default)]
    relationships: Vec<NativeRel>,
    #[serde(default)]
    properties: Vec<NativeProp>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct NativeClass {
    name: String,
    #[serde(default)]
    super_classes: Vec<String>,
    #[serde(default)]
    description: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct NativeRel {
    name: String,
    #[serde(default)]
    from_class: Option<String>,
    #[serde(default)]
    to_class: Option<String>,
    #[serde(default)]
    direction: Option<String>,
    /// Datatype properties carried by the relationship itself (issue #190).
    #[serde(default)]
    properties: Vec<NativeRelProp>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct NativeRelProp {
    name: String,
    #[serde(default)]
    datatype: Option<String>,
    #[serde(default)]
    required: bool,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct NativeProp {
    name: String,
    owner_class: String,
    #[serde(default)]
    datatype: Option<String>,
    #[serde(default)]
    required: bool,
    #[serde(default)]
    unique: bool,
}

pub struct NativeYamlAdapter;

impl OntologyAdapter for NativeYamlAdapter {
    fn name(&self) -> &'static str {
        "native_yaml"
    }

    fn detect(source: &[u8], path_hint: Option<&str>) -> bool {
        if path_hint.is_some_and(|p| p.ends_with(".linkml.yaml") || p.ends_with(".linkml.yml")) {
            return false;
        }
        if path_hint.is_some_and(|p| {
            p.ends_with(".native.yaml")
                || p.ends_with(".ontographia.yaml")
                || p.ends_with(".ont.yaml")
        }) {
            return true;
        }
        let trimmed = source.iter().take(512).copied().collect::<Vec<_>>();
        let text = String::from_utf8_lossy(&trimmed);
        text.contains("classes:") && !text.contains("linkml_version:")
    }

    fn parse(source: &[u8]) -> Result<CanonicalOntology> {
        let raw: NativeOntology = serde_yaml::from_slice(source)?;
        let mut relationships = Vec::with_capacity(raw.relationships.len());
        for r in raw.relationships {
            let rel_name = r.name.clone();
            let mut properties = Vec::with_capacity(r.properties.len());
            for p in r.properties {
                properties.push(RelPropertyDef {
                    name: p.name,
                    iri: None,
                    datatype: parse_datatype(p.datatype.as_deref()),
                    required: p.required,
                });
            }
            relationships.push(RelDef {
                name: rel_name.clone(),
                iri: None,
                from_class: r.from_class,
                to_class: r.to_class,
                direction: parse_direction(&rel_name, r.direction.as_deref())?,
                properties,
            });
        }
        let ontology = CanonicalOntology {
            namespaces: raw.namespaces,
            classes: raw
                .classes
                .into_iter()
                .map(|c| ClassDef {
                    name: c.name,
                    iri: None,
                    super_classes: c.super_classes,
                    description: c.description,
                })
                .collect(),
            relationships,
            properties: raw
                .properties
                .into_iter()
                .map(|p| PropertyDef {
                    name: p.name,
                    iri: None,
                    owner_class: p.owner_class,
                    datatype: parse_datatype(p.datatype.as_deref()),
                    required: p.required,
                    unique: p.unique,
                })
                .collect(),
            constraints: vec![],
            source: SourceMetadata {
                format: Some("native_yaml".into()),
                uri: None,
                version: None,
            },
        };
        // The structural check runs in `AdapterRegistry::load` for every
        // format, so it is not repeated here.
        Ok(ontology)
    }

    fn supported_extensions() -> &'static [&'static str] {
        &[".native.yaml", ".ontographia.yaml", ".ont.yaml"]
    }
}

fn parse_direction(rel_name: &str, value: Option<&str>) -> Result<RelDirection> {
    match value {
        // Omitted direction still defaults to out.
        None => Ok(RelDirection::Out),
        Some("out") => Ok(RelDirection::Out),
        Some("in") => Ok(RelDirection::In),
        Some("both") => Ok(RelDirection::Both),
        Some(other) => Err(OntographiaError::Validation(format!(
            "unrecognised direction '{other}' on relationship '{rel_name}' \
             (expected 'out', 'in' or 'both')"
        ))),
    }
}

fn parse_datatype(value: Option<&str>) -> Datatype {
    match value.unwrap_or("string").to_lowercase().as_str() {
        "integer" | "int" => Datatype::Integer,
        "float" | "double" | "decimal" => Datatype::Float,
        "boolean" | "bool" => Datatype::Boolean,
        "date" => Datatype::Date,
        "datetime" | "date_time" => Datatype::DateTime,
        "iri" | "uri" => Datatype::Iri,
        _ => Datatype::String,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // The structural check lives in `AdapterRegistry::load`, so these tests go
    // through the shared load entry point (CLI / FFI / Python) rather than
    // calling the adapter directly.
    use crate::registry::load_ontology;

    fn parse(yaml: &str) -> Result<CanonicalOntology> {
        load_ontology(yaml.as_bytes(), Some("fixture.native.yaml"))
    }

    fn err_msg(yaml: &str) -> String {
        parse(yaml).unwrap_err().to_string()
    }

    fn valid() -> String {
        "\
classes:
  - name: A
  - name: B
relationships:
  - name: R
    from_class: A
    to_class: B
    direction: out
properties:
  - name: id
    owner_class: A
    datatype: string
"
        .to_string()
    }

    #[test]
    fn parses_native_yaml() {
        let yaml = include_str!("../../../examples/manufacturing.native.yaml");
        let ont = parse(yaml).unwrap();
        assert_eq!(ont.classes[0].name, "Product");
    }

    #[test]
    fn committed_native_examples_still_load() {
        for yaml in [
            include_str!("../../../examples/manufacturing.native.yaml"),
            include_str!("../../../examples/part_usage.native.yaml"),
            include_str!("../../../examples/movies.native.yaml"),
            include_str!("../../../examples/link_evidence.native.yaml"),
            include_str!("../../../examples/plm/plm.native.yaml"),
        ] {
            parse(yaml).unwrap_or_else(|e| panic!("committed example must load: {e}"));
        }
    }

    #[test]
    fn issue_reproduction_fails_load() {
        // Exact YAML from issue #165: undeclared Ghost, duplicate R,
        // unknown bogus_key. serde rejects the unknown key first.
        let yaml = "\
classes:
  - name: A
  - name: B
relationships:
  - name: R
    from_class: A
    to_class: Ghost      # not declared
    direction: out
    bogus_key: 1         # unknown key
  - name: R              # duplicate name
    from_class: B
    to_class: A
    direction: out
properties:
  - name: id
    owner_class: A
    datatype: string
";
        let msg = err_msg(yaml);
        assert!(msg.contains("bogus_key"), "{msg}");
    }

    #[test]
    fn structural_reproduction_names_ghost_and_duplicate_r() {
        // Issue #165 reproduction without the unknown key, so the
        // structural check runs and names every offender.
        let yaml = "\
classes:
  - name: A
  - name: B
relationships:
  - name: R
    from_class: A
    to_class: Ghost
    direction: out
  - name: R
    from_class: B
    to_class: A
    direction: out
properties:
  - name: id
    owner_class: A
    datatype: string
";
        let msg = err_msg(yaml);
        assert!(
            msg.contains("undeclared class 'Ghost' in to_class of relationship 'R'")
                && msg.contains("duplicate relationship name 'R'"),
            "{msg}"
        );
    }

    #[test]
    fn rejects_unknown_top_level_key() {
        let mut yaml = valid();
        yaml.push_str("bogus_top_level: 1\n");
        let msg = err_msg(&yaml);
        assert!(msg.contains("bogus_top_level"), "{msg}");
    }

    #[test]
    fn rejects_unknown_key_on_class() {
        let yaml = "\
classes:
  - name: A
    bogus_key: 1
";
        let msg = err_msg(yaml);
        assert!(msg.contains("bogus_key"), "{msg}");
    }

    #[test]
    fn rejects_unknown_key_on_property() {
        let yaml = "\
classes:
  - name: A
properties:
  - name: id
    owner_class: A
    bogus_key: 1
";
        let msg = err_msg(yaml);
        assert!(msg.contains("bogus_key"), "{msg}");
    }

    #[test]
    fn rejects_undeclared_relationship_class() {
        let yaml = "\
classes:
  - name: A
  - name: B
relationships:
  - name: R
    from_class: A
    to_class: B
    direction: out
  - name: S
    from_class: A
    to_class: Ghost
properties:
  - name: id
    owner_class: A
    datatype: string
";
        let msg = err_msg(yaml);
        assert!(
            msg.contains("undeclared class 'Ghost' in to_class of relationship 'S'"),
            "{msg}"
        );
    }

    #[test]
    fn rejects_duplicate_relationship_name() {
        // Two derived_from pairs with different from/to must fail instead
        // of letting schema.json keep only the last pair.
        let yaml = "\
classes:
  - name: A
  - name: B
relationships:
  - name: derived_from
    from_class: A
    to_class: B
    direction: out
  - name: derived_from
    from_class: B
    to_class: A
    direction: out
";
        let msg = err_msg(yaml);
        assert!(
            msg.contains("duplicate relationship name 'derived_from'"),
            "{msg}"
        );
    }

    #[test]
    fn rejects_duplicate_class_name() {
        let yaml = "\
classes:
  - name: A
  - name: A
";
        let msg = err_msg(yaml);
        assert!(msg.contains("duplicate class name 'A'"), "{msg}");
    }

    #[test]
    fn rejects_undeclared_super_class() {
        let yaml = "\
classes:
  - name: A
    super_classes: [Ghost]
";
        let msg = err_msg(yaml);
        assert!(
            msg.contains("undeclared class 'Ghost' in super_classes of class 'A'"),
            "{msg}"
        );
    }

    #[test]
    fn rejects_undeclared_owner_class() {
        let yaml = "\
classes:
  - name: A
properties:
  - name: id
    owner_class: Ghost
";
        let msg = err_msg(yaml);
        assert!(
            msg.contains("undeclared class 'Ghost' in owner_class of property 'id'"),
            "{msg}"
        );
    }

    #[test]
    fn rejects_duplicate_property_on_class() {
        let mut yaml = valid();
        yaml.push_str("  - name: id\n    owner_class: A\n    datatype: integer\n");
        let msg = err_msg(&yaml);
        assert!(
            msg.contains("duplicate property 'id' on class 'A'"),
            "{msg}"
        );
    }

    #[test]
    fn unrecognised_direction_fails() {
        for bad in ["bogus", "OUT", "In", "Both"] {
            let yaml = format!(
                "classes:\n  - name: A\n  - name: B\nrelationships:\n  - name: R\n    \
                 from_class: A\n    to_class: B\n    direction: {bad}\n"
            );
            let msg = err_msg(&yaml);
            assert!(
                msg.contains("unrecognised direction") && msg.contains(bad),
                "direction={bad:?}: {msg}"
            );
        }
        // The empty string is not a direction either.
        let yaml = "\
classes:
  - name: A
  - name: B
relationships:
  - name: R
    from_class: A
    to_class: B
    direction: ''
";
        let msg = err_msg(yaml);
        assert!(msg.contains("unrecognised direction ''"), "{msg}");
    }

    #[test]
    fn omitted_direction_defaults_to_out() {
        let yaml = "\
classes:
  - name: A
  - name: B
relationships:
  - name: R
    from_class: A
    to_class: B
";
        let ont = parse(yaml).unwrap();
        assert_eq!(ont.relationships[0].direction, RelDirection::Out);
    }

    #[test]
    fn explicit_directions_parse() {
        for (raw, expected) in [
            ("out", RelDirection::Out),
            ("in", RelDirection::In),
            ("both", RelDirection::Both),
        ] {
            let yaml = format!(
                "classes:\n  - name: A\n  - name: B\nrelationships:\n  - name: R\n    \
                 from_class: A\n    to_class: B\n    direction: {raw}\n"
            );
            let ont = parse(&yaml).unwrap_or_else(|e| panic!("direction {raw:?}: {e}"));
            assert_eq!(ont.relationships[0].direction, expected);
        }
    }

    // --- Issue #190: relationship properties in native YAML.

    fn rel_props_yaml() -> String {
        "\
classes:
  - name: Dataset
  - name: Robot
relationships:
  - name: uses
    from_class: Dataset
    to_class: Robot
    direction: out
    properties:
      - name: asserting_source
        datatype: iri
        required: true
      - name: retrieved_at
        datatype: datetime
"
        .to_string()
    }

    #[test]
    fn parses_relationship_properties() {
        let ont = parse(&rel_props_yaml()).unwrap();
        let rel = ont.resolve_relationship("uses").unwrap();
        assert_eq!(rel.properties.len(), 2);
        assert_eq!(rel.properties[0].name, "asserting_source");
        assert_eq!(rel.properties[0].datatype, Datatype::Iri);
        assert!(rel.properties[0].required);
        assert_eq!(rel.properties[1].name, "retrieved_at");
        assert_eq!(rel.properties[1].datatype, Datatype::DateTime);
        assert!(!rel.properties[1].required);
        // Resolvable through the shared COM helper.
        assert!(ont
            .resolve_relationship_property("uses", "asserting_source")
            .is_some());
        assert!(ont.resolve_relationship_property("uses", "nope").is_none());
    }

    #[test]
    fn relationship_property_datatype_defaults_to_string() {
        let mut yaml = rel_props_yaml();
        yaml.push_str("      - name: note\n");
        let ont = parse(&yaml).unwrap();
        let note = ont.resolve_relationship_property("uses", "note").unwrap();
        assert_eq!(note.datatype, Datatype::String);
        assert!(!note.required);
    }

    #[test]
    fn rejects_unknown_key_on_relationship_property() {
        let mut yaml = rel_props_yaml();
        yaml.push_str("      - name: note\n        bogus_key: 1\n");
        let msg = err_msg(&yaml);
        assert!(msg.contains("bogus_key"), "{msg}");
    }

    #[test]
    fn rejects_unknown_key_on_relationship() {
        let mut yaml = rel_props_yaml();
        yaml.push_str("    bogus_key: 1\n");
        let msg = err_msg(&yaml);
        assert!(msg.contains("bogus_key"), "{msg}");
    }

    #[test]
    fn rejects_duplicate_relationship_property() {
        let mut yaml = rel_props_yaml();
        yaml.push_str("      - name: asserting_source\n        datatype: iri\n");
        let msg = err_msg(&yaml);
        assert!(
            msg.contains("duplicate property 'asserting_source' on relationship 'uses'"),
            "{msg}"
        );
    }

    #[test]
    fn committed_link_evidence_example_loads() {
        let yaml = include_str!("../../../examples/link_evidence.native.yaml");
        let ont = parse(yaml).unwrap();
        assert!(ont
            .resolve_relationship_property("uses", "asserting_source")
            .is_some());
    }
}
