use ontographia_core::com::{
    CanonicalOntology, ClassDef, Datatype, PropertyDef, RelDef, RelDirection, SourceMetadata,
};
use ontographia_core::error::{OntographiaError, Result};

use crate::registry::OntologyAdapter;

/// One `[Term]` stanza, collected before id-to-name resolution.
struct TermRec {
    id: Option<String>,
    name: Option<String>,
    is_a: Vec<String>,
    rels: Vec<(String, String)>,
}

impl TermRec {
    fn new() -> Self {
        Self {
            id: None,
            name: None,
            is_a: Vec::new(),
            rels: Vec::new(),
        }
    }
}

/// One `[Typedef]` stanza. Typedefs declare relationship types, so they map
/// to COM relationships — not to classes with an undeclared superclass.
struct TypedefRec {
    id: Option<String>,
    name: Option<String>,
}

enum Stanza {
    Term,
    Typedef,
    Other,
}

pub struct OboAdapter;

impl OntologyAdapter for OboAdapter {
    fn name(&self) -> &'static str {
        "obo"
    }

    fn detect(source: &[u8], path_hint: Option<&str>) -> bool {
        if path_hint.is_some_and(|p| p.ends_with(".obo")) {
            return true;
        }
        let text = String::from_utf8_lossy(source);
        text.starts_with("format-version:") || text.contains("[Term]")
    }

    fn parse(source: &[u8]) -> Result<CanonicalOntology> {
        let text =
            std::str::from_utf8(source).map_err(|e| OntographiaError::Parse(e.to_string()))?;

        // Stanza pass: collect every `[Term]` / `[Typedef]` before resolving
        // cross-references, so a forward `is_a` / `relationship` target (and
        // a `[Typedef]` declared after the term that uses it) both resolve.
        let mut terms: Vec<TermRec> = Vec::new();
        let mut typedefs: Vec<TypedefRec> = Vec::new();
        let mut stanza = Stanza::Other;
        let mut current = TermRec::new();

        let flush = |stanza: &Stanza,
                     current: &TermRec,
                     terms: &mut Vec<TermRec>,
                     typedefs: &mut Vec<TypedefRec>| {
            match stanza {
                Stanza::Term => terms.push(TermRec {
                    id: current.id.clone(),
                    name: current.name.clone(),
                    is_a: current.is_a.clone(),
                    rels: current.rels.clone(),
                }),
                Stanza::Typedef => typedefs.push(TypedefRec {
                    id: current.id.clone(),
                    name: current.name.clone(),
                }),
                Stanza::Other => {}
            }
        };

        for line in text.lines() {
            let line = line.trim();
            if line.starts_with('[') && line.ends_with(']') {
                flush(&stanza, &current, &mut terms, &mut typedefs);
                stanza = match line {
                    "[Term]" => Stanza::Term,
                    "[Typedef]" => Stanza::Typedef,
                    _ => Stanza::Other,
                };
                current = TermRec::new();
            } else if let Some(id) = line.strip_prefix("id: ") {
                current.id = Some(id.trim().to_string());
            } else if let Some(name) = line.strip_prefix("name: ") {
                current.name = Some(name.trim().to_string());
            } else if let Some(parent) = line.strip_prefix("is_a: ") {
                let parent = parent.split('!').next().unwrap_or(parent).trim();
                current.is_a.push(parent.to_string());
            } else if let Some(rel) = line.strip_prefix("relationship: ") {
                let mut parts = rel.split_whitespace();
                if let (Some(rel_type), Some(target)) = (parts.next(), parts.next()) {
                    let target = target.split('!').next().unwrap_or(target);
                    current
                        .rels
                        .push((rel_type.to_string(), target.to_string()));
                }
            }
        }
        flush(&stanza, &current, &mut terms, &mut typedefs);

        // OBO stanzas reference each other by id while COM classes are named
        // by the term's `name:`. Resolve ids to names so `super_classes` and
        // relationship targets point at declared class names; an unknown id
        // keeps its raw form and the structural check names it.
        let term_name = |id: &str| -> String {
            terms
                .iter()
                .find(|t| t.id.as_deref() == Some(id))
                .map(|t| t.name.clone().unwrap_or_else(|| id.to_string()))
                .unwrap_or_else(|| id.to_string())
        };
        let typedef_name = |id: &str| -> String {
            typedefs
                .iter()
                .find(|t| t.id.as_deref() == Some(id))
                .map(|t| t.name.clone().unwrap_or_else(|| id.to_string()))
                .unwrap_or_else(|| id.to_string())
        };

        let mut classes: Vec<ClassDef> = Vec::new();
        let mut relationships: Vec<RelDef> = Vec::new();
        let mut properties: Vec<PropertyDef> = Vec::new();

        // One relationship per `[Typedef]` stanza, so a duplicate typedef
        // name reaches the structural check instead of overwriting the
        // earlier declaration.
        for typedef in &typedefs {
            let Some(id) = &typedef.id else { continue };
            relationships.push(RelDef {
                name: typedef.name.clone().unwrap_or_else(|| id.clone()),
                iri: Some(id.clone()),
                from_class: None,
                to_class: None,
                direction: RelDirection::Out,
                properties: vec![],
            });
        }

        for term in &terms {
            let Some(id) = &term.id else { continue };
            let class_name = term.name.clone().unwrap_or_else(|| id.clone());
            classes.push(ClassDef {
                name: class_name.clone(),
                iri: Some(id.clone()),
                super_classes: term.is_a.iter().map(|parent| term_name(parent)).collect(),
                description: None,
                irdi: None,
                exact_mappings: vec![],
            });
            properties.push(PropertyDef {
                name: "label".into(),
                iri: None,
                owner_class: class_name.clone(),
                datatype: Datatype::String,
                required: true,
                unique: false,
                identifier: false,
                unit: None,
                irdi: None,
                exact_mappings: vec![],
            });
            for (rel_type, target) in &term.rels {
                let rel_name = typedef_name(rel_type);
                let to_class = term_name(target);
                if let Some(rel) = relationships.iter_mut().find(|r| r.name == rel_name) {
                    // A declared type used from a term: the first use binds
                    // the endpoints; later uses of the same type do not
                    // create duplicate relationships.
                    if rel.from_class.is_none() {
                        rel.from_class = Some(class_name.clone());
                    }
                    if rel.to_class.is_none() {
                        rel.to_class = Some(to_class);
                    }
                } else {
                    relationships.push(RelDef {
                        name: rel_name,
                        iri: None,
                        from_class: Some(class_name.clone()),
                        to_class: Some(to_class),
                        direction: RelDirection::Out,
                        properties: vec![],
                    });
                }
            }
        }

        Ok(CanonicalOntology {
            classes,
            relationships,
            properties,
            constraints: vec![],
            namespaces: indexmap::IndexMap::new(),
            source: SourceMetadata {
                format: Some("obo".into()),
                uri: None,
                version: None,
            },
        })
    }

    fn supported_extensions() -> &'static [&'static str] {
        &[".obo"]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_obo() {
        let obo = include_str!("../../../examples/manufacturing.obo");
        let ont = OboAdapter::parse(obo.as_bytes()).unwrap();
        assert!(!ont.classes.is_empty());
    }

    /// `[Typedef]` stanzas declare relationship types: they must not become
    /// classes with the undeclared superclass `relationship`, and they must
    /// not swallow the preceding `[Term]` (issue #186).
    #[test]
    fn typedefs_map_to_relationships_not_classes() {
        let obo = include_str!("../../../examples/manufacturing.obo");
        let ont = OboAdapter::parse(obo.as_bytes()).unwrap();

        // Every term survives, including the one that used to be dropped
        // when `[Typedef]` continued the term stanza.
        let class_names: Vec<&str> = ont.classes.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(
            class_names,
            vec!["Product", "Part", "Supplier", "Plant", "Line", "Lot"]
        );
        assert!(!ont.classes.iter().any(|c| c.name == "produced_on"));

        let rel_names: Vec<&str> = ont.relationships.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(rel_names, vec!["has_part", "supplied_by", "produced_on"]);
        for rel in &ont.relationships {
            assert!(
                rel.from_class.is_none() && rel.to_class.is_none(),
                "{} has no domain/range in this file",
                rel.name
            );
        }

        // No class still points at the undeclared `relationship` class.
        for class in &ont.classes {
            assert!(
                class.super_classes.is_empty(),
                "{} must not inherit the undeclared `relationship` class",
                class.name
            );
        }
        // Each term keeps its label property.
        assert_eq!(ont.properties.len(), ont.classes.len());
        assert!(ont
            .properties
            .iter()
            .all(|p| p.name == "label" && p.required));
    }

    /// `is_a` / `relationship` targets are term ids; they resolve to the
    /// referenced term's name so the COM references declared classes.
    #[test]
    fn ids_resolve_to_term_names() {
        let obo = "\
format-version: 1.2

[Term]
id: MFG:0000001
name: Product

[Term]
id: MFG:0000002
name: Part
is_a: MFG:0000001 ! Product

[Typedef]
id: has_part
name: has_part

[Term]
id: MFG:0000003
name: Lot
relationship: has_part MFG:0000002 ! Part
";
        let ont = OboAdapter::parse(obo.as_bytes()).unwrap();

        let part = ont.resolve_class("Part").unwrap();
        assert_eq!(part.super_classes, vec!["Product".to_string()]);

        let has_part = ont.resolve_relationship("has_part").unwrap();
        assert_eq!(has_part.from_class.as_deref(), Some("Lot"));
        assert_eq!(has_part.to_class.as_deref(), Some("Part"));
    }

    /// Two terms using the same relationship type produce one relationship
    /// (first use binds the endpoints), not a duplicate name.
    #[test]
    fn repeated_relationship_use_does_not_duplicate() {
        let obo = "\
format-version: 1.2

[Typedef]
id: has_part
name: has_part

[Term]
id: MFG:0000001
name: Product
relationship: has_part MFG:0000002

[Term]
id: MFG:0000002
name: Part
relationship: has_part MFG:0000003

[Term]
id: MFG:0000003
name: Bolt
";
        let ont = OboAdapter::parse(obo.as_bytes()).unwrap();
        let has_part: Vec<&RelDef> = ont
            .relationships
            .iter()
            .filter(|r| r.name == "has_part")
            .collect();
        assert_eq!(has_part.len(), 1);
        assert_eq!(has_part[0].from_class.as_deref(), Some("Product"));
        assert_eq!(has_part[0].to_class.as_deref(), Some("Part"));
    }
}
