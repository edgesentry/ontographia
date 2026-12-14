use ontographia_core::com::{CanonicalOntology, Constraint, ConstraintKind};
use ontographia_core::error::Result;

use crate::registry::OntologyAdapter;
use crate::turtle_owl::TurtleOwlAdapter;

pub struct ShaclAdapter;

impl OntologyAdapter for ShaclAdapter {
    fn name(&self) -> &'static str {
        "shacl"
    }

    fn detect(source: &[u8], path_hint: Option<&str>) -> bool {
        if path_hint.is_some_and(|p| p.ends_with(".shacl.ttl") || p.contains("shacl")) {
            return true;
        }
        let text = String::from_utf8_lossy(source);
        text.contains("sh:NodeShape") || text.contains("sh:PropertyShape")
    }

    fn parse(source: &[u8]) -> Result<CanonicalOntology> {
        let mut ont = TurtleOwlAdapter::parse(source)?;
        ont.constraints.extend(extract_shacl_constraints(source)?);
        ont.source.format = Some("shacl".into());
        Ok(ont)
    }

    fn supported_extensions() -> &'static [&'static str] {
        &[".shacl.ttl"]
    }
}

fn extract_shacl_constraints(source: &[u8]) -> Result<Vec<Constraint>> {
    let text = String::from_utf8_lossy(source);
    let mut constraints = Vec::new();

    for line in text.lines() {
        let line = line.trim();
        if line.contains("sh:targetClass") {
            if let Some(target) = extract_iri_local(line, "sh:targetClass") {
                constraints.push(Constraint {
                    kind: ConstraintKind::MinCount,
                    target_class: target,
                    property: None,
                    value: Some(serde_json::json!(1)),
                });
            }
        }
        if line.contains("sh:datatype") {
            if let (Some(target), Some(prop)) =
                (extract_shape_target(&text), extract_property_path(line))
            {
                constraints.push(Constraint {
                    kind: ConstraintKind::Datatype,
                    target_class: target,
                    property: Some(prop),
                    value: extract_literal_after(line, "sh:datatype"),
                });
            }
        }
        if line.contains("sh:pattern") {
            if let (Some(target), Some(prop)) =
                (extract_shape_target(&text), extract_property_path(line))
            {
                constraints.push(Constraint {
                    kind: ConstraintKind::Pattern,
                    target_class: target,
                    property: Some(prop),
                    value: extract_literal_after(line, "sh:pattern"),
                });
            }
        }
    }

    Ok(constraints)
}

fn extract_iri_local(line: &str, key: &str) -> Option<String> {
    line.split(key).nth(1).map(|rest| {
        let cleaned = rest
            .trim()
            .trim_matches(|c| c == '.' || c == ';')
            .trim()
            .trim_start_matches('<')
            .trim_end_matches('>');
        cleaned
            .rsplit_once('#')
            .or_else(|| cleaned.rsplit_once('/'))
            .or_else(|| cleaned.rsplit_once(':'))
            .map(|(_, local)| local.to_string())
            .unwrap_or_else(|| cleaned.to_string())
    })
}

fn extract_shape_target(text: &str) -> Option<String> {
    text.lines()
        .find(|l| l.contains("sh:targetClass"))
        .and_then(|l| extract_iri_local(l, "sh:targetClass"))
}

fn extract_property_path(line: &str) -> Option<String> {
    line.split("sh:path").nth(1).map(|rest| {
        rest.trim()
            .trim_matches(|c| c == '.' || c == ';')
            .trim()
            .trim_start_matches('<')
            .trim_end_matches('>')
            .rsplit('/')
            .next_back()
            .unwrap_or("")
            .to_string()
    })
}

fn extract_literal_after(line: &str, key: &str) -> Option<serde_json::Value> {
    line.split(key).nth(1).map(|rest| {
        let lit = rest
            .trim()
            .trim_matches(|c| c == '.' || c == ';')
            .trim()
            .trim_matches('"');
        serde_json::Value::String(lit.to_string())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_shacl() {
        let ttl = "@prefix sh: <http://www.w3.org/ns/shacl#> .\n_:shape a sh:NodeShape ; sh:targetClass ex:Person .";
        assert!(ShaclAdapter::detect(
            ttl.as_bytes(),
            Some("shape.shacl.ttl")
        ));
    }

    /// A SHACL shape file reuses the turtle/OWL mapping, so its COM must be
    /// valid for the registry-wide structural check: datatype ranges stay
    /// properties, and the extracted constraints survive (issue #186).
    #[test]
    fn parses_shacl_ontology_valid_for_structural_check() {
        let ttl = r#"
@prefix ex: <http://example.org/ontographia/check#> .
@prefix owl: <http://www.w3.org/2002/07/owl#> .
@prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> .
@prefix sh: <http://www.w3.org/ns/shacl#> .
ex:Person a owl:Class .
ex:name a owl:DatatypeProperty ;
    rdfs:domain ex:Person ;
    rdfs:range <http://www.w3.org/2001/XMLSchema#string> .
_:shape a sh:NodeShape ;
    sh:targetClass ex:Person ;
    sh:property [
        sh:path ex:name ;
        sh:datatype <http://www.w3.org/2001/XMLSchema#string> ;
        sh:minCount 1
    ] .
"#;
        let ont = ShaclAdapter::parse(ttl.as_bytes()).unwrap();
        assert!(ont.resolve_class("Person").is_some());
        let name = ont.resolve_property("Person", "name").unwrap();
        assert_eq!(name.datatype, ontographia_core::com::Datatype::String);
        assert!(!ont.relationships.iter().any(|r| r.name == "name"));
        assert!(!ont.constraints.is_empty());
        ont.validate_structure().unwrap();
    }
}
