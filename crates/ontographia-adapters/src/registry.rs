use ontographia_core::com::CanonicalOntology;
use ontographia_core::error::{OntographiaError, Result};

pub trait OntologyAdapter {
    fn name(&self) -> &'static str;
    fn detect(source: &[u8], path_hint: Option<&str>) -> bool;
    fn parse(source: &[u8]) -> Result<CanonicalOntology>
    where
        Self: Sized;
    fn supported_extensions() -> &'static [&'static str];
}

pub struct AdapterRegistry;

const REMOVED_LEGACY_YAML_ERROR: &str =
    "the custom native YAML ontology format (`.native.yaml`, `.ontographia.yaml`, `.ont.yaml`, \
     `native_yaml`) has been removed; migrate your ontology to LinkML (`.linkml.yaml`) or \
     another open standard (SAMM, SHACL, Turtle/OWL, OBO, JSON-LD, SKOS)";

fn is_removed_legacy_yaml_hint(path_hint: Option<&str>) -> bool {
    path_hint.is_some_and(|hint| {
        let lower = hint.trim().to_ascii_lowercase();
        lower == "native_yaml"
            || lower == "native-yaml"
            || lower.ends_with(".native.yaml")
            || lower.ends_with(".native.yml")
            || lower.ends_with(".ontographia.yaml")
            || lower.ends_with(".ont.yaml")
    })
}

fn looks_like_removed_legacy_yaml_content(source: &[u8]) -> bool {
    let Ok(value) = serde_yaml::from_slice::<serde_yaml::Value>(source) else {
        return false;
    };
    let Some(map) = value.as_mapping() else {
        return false;
    };
    if map.contains_key("linkml_version") || map.contains_key("slots") {
        return false;
    }
    let has_classes_seq = map.get("classes").is_some_and(|v| v.is_sequence());
    let has_rels_seq = map.get("relationships").is_some_and(|v| v.is_sequence());
    let has_props_seq = map.get("properties").is_some_and(|v| v.is_sequence());
    has_classes_seq || has_rels_seq || has_props_seq
}

impl AdapterRegistry {
    pub fn load(source: &[u8], path_hint: Option<&str>) -> Result<CanonicalOntology> {
        if is_removed_legacy_yaml_hint(path_hint) {
            return Err(OntographiaError::UnsupportedFormat(
                REMOVED_LEGACY_YAML_ERROR.into(),
            ));
        }

        let ontology = if crate::linkml::LinkMlAdapter::detect(source, path_hint) {
            crate::linkml::LinkMlAdapter::parse(source)?
        } else if crate::obo::OboAdapter::detect(source, path_hint) {
            crate::obo::OboAdapter::parse(source)?
        } else if crate::jsonld::JsonLdAdapter::detect(source, path_hint) {
            crate::jsonld::JsonLdAdapter::parse(source)?
        } else if crate::json_schema::JsonSchemaAdapter::detect(source, path_hint) {
            // Runs after JsonLdAdapter so JSON-LD documents (`@context` /
            // `@graph`) are never misclassified as JSON Schema.
            crate::json_schema::JsonSchemaAdapter::parse(source)?
        } else if crate::samm::SammAdapter::detect(source, path_hint) {
            // SAMM Aspect Models are Turtle too, but belong to the SAMM
            // mapping: this content-based probe runs before the Turtle/OWL
            // one (which would otherwise claim any `.ttl` file), so a SAMM
            // model never loads as 0 classes / 0 relationships (issue #200).
            crate::samm::SammAdapter::parse(source)?
        } else if crate::turtle_owl::TurtleOwlAdapter::detect(source, path_hint) {
            crate::turtle_owl::TurtleOwlAdapter::parse(source)?
        } else if crate::shacl::ShaclAdapter::detect(source, path_hint) {
            crate::shacl::ShaclAdapter::parse(source)?
        } else if crate::skos::SkosAdapter::detect(source, path_hint) {
            crate::skos::SkosAdapter::parse(source)?
        } else if looks_like_removed_legacy_yaml_content(source) {
            return Err(OntographiaError::UnsupportedFormat(
                REMOVED_LEGACY_YAML_ERROR.into(),
            ));
        } else {
            return Err(OntographiaError::UnsupportedFormat(
                "could not detect ontology format".into(),
            ));
        };
        // Structural check for every format the registry can load, so a
        // malformed ontology cannot pass `load_ontology` /
        // `load_ontology_from_path` regardless of the adapter that parsed it.
        ontology.validate_structure()?;
        Ok(ontology)
    }
}

pub fn load_ontology(source: &[u8], path_hint: Option<&str>) -> Result<CanonicalOntology> {
    AdapterRegistry::load(source, path_hint)
}

pub fn load_ontology_from_path(path: impl AsRef<std::path::Path>) -> Result<CanonicalOntology> {
    let path = path.as_ref();
    let bytes = std::fs::read(path)?;
    AdapterRegistry::load(&bytes, path.to_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn load(bytes: &[u8], path: &str) -> Result<CanonicalOntology> {
        load_ontology(bytes, Some(path))
    }

    fn err_msg(bytes: &[u8], path: &str) -> String {
        load(bytes, path).unwrap_err().to_string()
    }

    #[test]
    fn loads_linkml_by_extension() {
        let yaml = include_str!("../../../examples/manufacturing.linkml.yaml");
        let ont = load_ontology(yaml.as_bytes(), Some("manufacturing.linkml.yaml")).unwrap();
        assert!(!ont.classes.is_empty());
    }

    /// Every committed example must load through the registry with the
    /// structural check on (issue #186).
    #[test]
    fn committed_examples_load_for_every_format() {
        for (path, bytes) in [
            (
                "manufacturing.linkml.yaml",
                include_str!("../../../examples/manufacturing.linkml.yaml"),
            ),
            (
                "part_usage.linkml.yaml",
                include_str!("../../../examples/part_usage.linkml.yaml"),
            ),
            (
                "movies.linkml.yaml",
                include_str!("../../../examples/movies.linkml.yaml"),
            ),
            (
                "link_evidence.linkml.yaml",
                include_str!("../../../examples/link_evidence.linkml.yaml"),
            ),
            (
                "plm/plm.linkml.yaml",
                include_str!("../../../examples/plm/plm.linkml.yaml"),
            ),
            (
                "manufacturing.owl.ttl",
                include_str!("../../../examples/manufacturing.owl.ttl"),
            ),
            (
                "manufacturing.jsonld",
                include_str!("../../../examples/manufacturing.jsonld"),
            ),
            (
                "manufacturing.obo",
                include_str!("../../../examples/manufacturing.obo"),
            ),
        ] {
            load(bytes.as_bytes(), path).unwrap_or_else(|e| panic!("{path}: {e}"));
        }
    }

    // --- Turtle / OWL: genuine structural faults fail load and name the
    // offender. Datatype ranges must not mask these failures (issue #186).

    const OWL_PREFIXES: &str = "\
@prefix ex: <http://example.org/ontographia/check#> .
@prefix owl: <http://www.w3.org/2002/07/owl#> .
@prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> .
";

    #[test]
    fn owl_undeclared_range_class_fails_load() {
        let ttl = format!(
            "{OWL_PREFIXES}\
ex:A a owl:Class .
ex:B a owl:Class .
ex:has_ghost a owl:ObjectProperty ;
    rdfs:domain ex:A ;
    rdfs:range ex:Ghost .
"
        );
        let msg = err_msg(ttl.as_bytes(), "ghost.owl.ttl");
        assert!(
            msg.contains("undeclared class 'Ghost' in to_class of relationship 'has_ghost'"),
            "{msg}"
        );
    }

    #[test]
    fn owl_duplicate_relationship_name_fails_load() {
        let ttl = format!(
            "{OWL_PREFIXES}\
ex:A a owl:Class .
ex:B a owl:Class .
ex:linked a owl:ObjectProperty ;
    rdfs:domain ex:A ;
    rdfs:range ex:B .
<http://example.org/ontographia/other#linked> a owl:ObjectProperty ;
    rdfs:domain ex:B ;
    rdfs:range ex:A .
"
        );
        let msg = err_msg(ttl.as_bytes(), "dup-rel.owl.ttl");
        assert!(
            msg.contains("duplicate relationship name 'linked'"),
            "{msg}"
        );
    }

    #[test]
    fn owl_duplicate_class_name_fails_load() {
        let ttl = format!(
            "{OWL_PREFIXES}\
ex:Widget a owl:Class .
<http://example.org/ontographia/other#Widget> a owl:Class .
"
        );
        let msg = err_msg(ttl.as_bytes(), "dup-class.owl.ttl");
        assert!(msg.contains("duplicate class name 'Widget'"), "{msg}");
    }

    // --- JSON-LD reaches the same turtle mapping, so the same genuine
    // faults fail load there too.

    const JSONLD_CONTEXT: &str = r#"{
  "@context": {
    "ex": "http://example.org/ontographia/check#",
    "owl": "http://www.w3.org/2002/07/owl#",
    "rdfs": "http://www.w3.org/2000/01/rdf-schema#"
  },
  "@graph": ["#;

    #[test]
    fn jsonld_undeclared_range_class_fails_load() {
        let json = format!(
            r#"{JSONLD_CONTEXT}
    {{ "@id": "ex:A", "@type": "owl:Class" }},
    {{ "@id": "ex:B", "@type": "owl:Class" }},
    {{ "@id": "ex:has_ghost", "@type": "owl:ObjectProperty",
      "rdfs:domain": {{ "@id": "ex:A" }},
      "rdfs:range": {{ "@id": "ex:Ghost" }} }}
  ]
}}"#
        );
        let msg = err_msg(json.as_bytes(), "ghost.jsonld");
        assert!(
            msg.contains("undeclared class 'Ghost' in to_class of relationship 'has_ghost'"),
            "{msg}"
        );
    }

    #[test]
    fn jsonld_duplicate_relationship_name_fails_load() {
        let json = format!(
            r#"{JSONLD_CONTEXT}
    {{ "@id": "ex:A", "@type": "owl:Class" }},
    {{ "@id": "ex:B", "@type": "owl:Class" }},
    {{ "@id": "ex:linked", "@type": "owl:ObjectProperty",
      "rdfs:domain": {{ "@id": "ex:A" }},
      "rdfs:range": {{ "@id": "ex:B" }} }},
    {{ "@id": "http://example.org/ontographia/other#linked",
      "@type": "owl:ObjectProperty",
      "rdfs:domain": {{ "@id": "ex:B" }},
      "rdfs:range": {{ "@id": "ex:A" }} }}
  ]
}}"#
        );
        let msg = err_msg(json.as_bytes(), "dup-rel.jsonld");
        assert!(
            msg.contains("duplicate relationship name 'linked'"),
            "{msg}"
        );
    }

    #[test]
    fn jsonld_duplicate_class_name_fails_load() {
        let json = format!(
            r#"{JSONLD_CONTEXT}
    {{ "@id": "ex:Widget", "@type": "owl:Class" }},
    {{ "@id": "http://example.org/ontographia/other#Widget", "@type": "owl:Class" }}
  ]
}}"#
        );
        let msg = err_msg(json.as_bytes(), "dup-class.jsonld");
        assert!(msg.contains("duplicate class name 'Widget'"), "{msg}");
    }

    // --- OBO: `[Term]` and `[Typedef]` stanzas must map to the COM without
    // inventing undeclared classes.

    #[test]
    fn obo_undeclared_is_a_parent_fails_load() {
        let obo = "\
format-version: 1.2

[Term]
id: MFG:0000001
name: Widget

[Term]
id: MFG:0000002
name: Sprocket
is_a: MFG:9999999 ! Ghost
";
        let msg = err_msg(obo.as_bytes(), "ghost.obo");
        assert!(
            msg.contains("undeclared class 'MFG:9999999' in super_classes of class 'Sprocket'"),
            "{msg}"
        );
    }

    #[test]
    fn obo_undeclared_relationship_target_fails_load() {
        let obo = "\
format-version: 1.2

[Term]
id: MFG:0000001
name: Widget

[Typedef]
id: has_part
name: has_part

[Term]
id: MFG:0000002
name: Sprocket
relationship: has_part MFG:9999999 ! Ghost
";
        let msg = err_msg(obo.as_bytes(), "ghost-target.obo");
        assert!(
            msg.contains("undeclared class 'MFG:9999999' in to_class of relationship 'has_part'"),
            "{msg}"
        );
    }

    #[test]
    fn obo_duplicate_typedef_name_fails_load() {
        let obo = "\
format-version: 1.2

[Typedef]
id: has_part
name: has_part

[Typedef]
id: part_of
name: has_part
";
        let msg = err_msg(obo.as_bytes(), "dup-rel.obo");
        assert!(
            msg.contains("duplicate relationship name 'has_part'"),
            "{msg}"
        );
    }

    #[test]
    fn obo_duplicate_term_name_fails_load() {
        let obo = "\
format-version: 1.2

[Term]
id: MFG:0000001
name: Widget

[Term]
id: MFG:0000002
name: Widget
";
        let msg = err_msg(obo.as_bytes(), "dup-class.obo");
        assert!(msg.contains("duplicate class name 'Widget'"), "{msg}");
    }

    // --- SHACL and SKOS files reach their own adapters instead of the
    // general Turtle/OWL mapping (issue #188). The registry still runs the
    // structural check on those loads, so genuine faults fail there too.

    const SHACL_PREFIXES: &str = "\
@prefix ex: <http://example.org/ontographia/check#> .
@prefix owl: <http://www.w3.org/2002/07/owl#> .
@prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> .
@prefix sh: <http://www.w3.org/ns/shacl#> .
";

    const SKOS_PREFIXES: &str = "\
@prefix ex: <http://example.org/ontographia/check#> .
@prefix owl: <http://www.w3.org/2002/07/owl#> .
@prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> .
@prefix skos: <http://www.w3.org/2004/02/skos/core#> .
";

    #[test]
    fn shacl_ttl_path_loads_as_shacl() {
        // `@prefix`, an `owl:Class` and a `sh:NodeShape` in one file: the
        // Turtle/OWL probe used to claim it because of the `.ttl` suffix.
        let ttl = format!(
            "{SHACL_PREFIXES}\
ex:Person a owl:Class .
ex:name a owl:DatatypeProperty ;
    rdfs:domain ex:Person ;
    rdfs:range <http://www.w3.org/2001/XMLSchema#string> .
_:shape a sh:NodeShape ;
    sh:targetClass ex:Person .
"
        );
        let ont = load(ttl.as_bytes(), "shape.shacl.ttl").unwrap();
        assert_eq!(ont.source.format.as_deref(), Some("shacl"));
        assert!(ont.resolve_class("Person").is_some());
        assert!(!ont.constraints.is_empty());
    }

    #[test]
    fn skos_ttl_path_with_owl_class_loads_as_skos() {
        // An `owl:Class` plus `skos:Concept` / `skos:broader`: the
        // Turtle/OWL mapping used to keep only the OWL class and drop the
        // SKOS terms.
        let ttl = format!(
            "{SKOS_PREFIXES}\
ex:Thing a owl:Class .
ex:ConceptA a skos:Concept ;
    skos:broader ex:ConceptB .
ex:ConceptB a skos:Concept .
"
        );
        let ont = load(ttl.as_bytes(), "vocab.skos.ttl").unwrap();
        assert_eq!(ont.source.format.as_deref(), Some("skos"));
        assert!(ont.resolve_class("Thing").is_some());
        assert!(ont.resolve_class("Concept").is_some());
        for name in ["broader", "narrower", "related"] {
            assert!(ont.relationships.iter().any(|r| r.name == name), "{name}");
        }
    }

    #[test]
    fn skos_concepts_only_ttl_is_not_an_empty_load() {
        // Only `skos:Concept` and `skos:broader`: this used to succeed with
        // 0 classes and 0 relationships through the Turtle/OWL mapping.
        let ttl = format!(
            "{SKOS_PREFIXES}\
ex:ConceptA a skos:Concept ;
    skos:broader ex:ConceptB .
ex:ConceptB a skos:Concept .
"
        );
        let ont = load(ttl.as_bytes(), "concepts-only.skos.ttl").unwrap();
        assert_eq!(ont.source.format.as_deref(), Some("skos"));
        assert!(!ont.classes.is_empty());
        assert!(!ont.relationships.is_empty());
        assert!(ont.resolve_class("Concept").is_some());
        for name in ["broader", "narrower", "related"] {
            assert!(ont.relationships.iter().any(|r| r.name == name), "{name}");
        }
    }

    #[test]
    fn owl_turtle_example_still_loads_as_turtle_owl() {
        // Plain OWL/Turtle without SHACL or SKOS markers keeps the general
        // Turtle/OWL adapter (issue #188).
        let ttl = include_str!("../../../examples/manufacturing.owl.ttl");
        let ont = load(ttl.as_bytes(), "manufacturing.owl.ttl").unwrap();
        assert_eq!(ont.source.format.as_deref(), Some("turtle_owl"));
        assert!(ont.classes.iter().any(|c| c.name == "Product"));
    }

    #[test]
    fn shacl_undeclared_range_class_fails_load() {
        let ttl = format!(
            "{SHACL_PREFIXES}\
ex:A a owl:Class .
ex:B a owl:Class .
ex:has_ghost a owl:ObjectProperty ;
    rdfs:domain ex:A ;
    rdfs:range ex:Ghost .
_:shape a sh:NodeShape ;
    sh:targetClass ex:A .
"
        );
        let msg = err_msg(ttl.as_bytes(), "ghost.shacl.ttl");
        assert!(
            msg.contains("undeclared class 'Ghost' in to_class of relationship 'has_ghost'"),
            "{msg}"
        );
    }

    #[test]
    fn shacl_duplicate_class_name_fails_load() {
        let ttl = format!(
            "{SHACL_PREFIXES}\
ex:Widget a owl:Class .
<http://example.org/ontographia/other#Widget> a owl:Class .
_:shape a sh:NodeShape ;
    sh:targetClass ex:Widget .
"
        );
        let msg = err_msg(ttl.as_bytes(), "dup-class.shacl.ttl");
        assert!(msg.contains("duplicate class name 'Widget'"), "{msg}");
    }

    #[test]
    fn shacl_duplicate_relationship_name_fails_load() {
        let ttl = format!(
            "{SHACL_PREFIXES}\
ex:A a owl:Class .
ex:B a owl:Class .
ex:linked a owl:ObjectProperty ;
    rdfs:domain ex:A ;
    rdfs:range ex:B .
<http://example.org/ontographia/other#linked> a owl:ObjectProperty ;
    rdfs:domain ex:B ;
    rdfs:range ex:A .
_:shape a sh:NodeShape ;
    sh:targetClass ex:A .
"
        );
        let msg = err_msg(ttl.as_bytes(), "dup-rel.shacl.ttl");
        assert!(
            msg.contains("duplicate relationship name 'linked'"),
            "{msg}"
        );
    }

    #[test]
    fn skos_undeclared_range_class_fails_load() {
        let ttl = format!(
            "{SKOS_PREFIXES}\
ex:A a owl:Class .
ex:B a owl:Class .
ex:has_ghost a owl:ObjectProperty ;
    rdfs:domain ex:A ;
    rdfs:range ex:Ghost .
ex:ConceptA a skos:Concept .
"
        );
        let msg = err_msg(ttl.as_bytes(), "ghost.skos.ttl");
        assert!(
            msg.contains("undeclared class 'Ghost' in to_class of relationship 'has_ghost'"),
            "{msg}"
        );
    }

    #[test]
    fn skos_duplicate_class_name_fails_load() {
        let ttl = format!(
            "{SKOS_PREFIXES}\
ex:Widget a owl:Class .
<http://example.org/ontographia/other#Widget> a owl:Class .
ex:ConceptA a skos:Concept .
"
        );
        let msg = err_msg(ttl.as_bytes(), "dup-class.skos.ttl");
        assert!(msg.contains("duplicate class name 'Widget'"), "{msg}");
    }

    #[test]
    fn skos_duplicate_relationship_name_fails_load() {
        let ttl = format!(
            "{SKOS_PREFIXES}\
ex:A a owl:Class .
ex:B a owl:Class .
ex:linked a owl:ObjectProperty ;
    rdfs:domain ex:A ;
    rdfs:range ex:B .
<http://example.org/ontographia/other#linked> a owl:ObjectProperty ;
    rdfs:domain ex:B ;
    rdfs:range ex:A .
ex:ConceptA a skos:Concept .
"
        );
        let msg = err_msg(ttl.as_bytes(), "dup-rel.skos.ttl");
        assert!(
            msg.contains("duplicate relationship name 'linked'"),
            "{msg}"
        );
    }

    // --- LinkML: a repeated class key in the `classes` mapping fails load
    // instead of silently keeping the last declaration (issue #188).

    #[test]
    fn linkml_duplicate_class_name_fails_load() {
        let yaml = "\
id: http://example.org/ontographia/check
name: check
linkml_version: 1.7.0
classes:
  Widget:
    description: first
  Widget:
    description: second
slots: {}
";
        let msg = err_msg(yaml.as_bytes(), "dup-class.linkml.yaml");
        assert!(msg.contains("duplicate class name 'Widget'"), "{msg}");
    }
}
