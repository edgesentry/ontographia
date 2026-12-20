use indexmap::IndexMap;
use ontographia_core::com::{
    CanonicalOntology, ClassDef, Datatype, PropertyDef, RelDef, RelDirection, SourceMetadata,
};
use ontographia_core::error::{OntographiaError, Result};
use rio_api::model::Term;
use rio_api::parser::TriplesParser;
use rio_turtle::{TurtleError, TurtleParser};

use crate::registry::OntologyAdapter;

const OWL_CLASS: &str = "http://www.w3.org/2002/07/owl#Class";
const OWL_OBJECT_PROPERTY: &str = "http://www.w3.org/2002/07/owl#ObjectProperty";
const OWL_DATATYPE_PROPERTY: &str = "http://www.w3.org/2002/07/owl#DatatypeProperty";
const RDF_TYPE: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#type";
const RDFS_SUBCLASS_OF: &str = "http://www.w3.org/2000/01/rdf-schema#subClassOf";
const RDFS_DOMAIN: &str = "http://www.w3.org/2000/01/rdf-schema#domain";
const RDFS_RANGE: &str = "http://www.w3.org/2000/01/rdf-schema#range";
const XSD_NS: &str = "http://www.w3.org/2001/XMLSchema#";
const RDF_NS: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";

/// How one `rdfs:range` object classifies for the COM mapping.
enum RangeKind {
    /// IRI of a class — anything outside the built-in datatype namespaces.
    Class(String),
    /// IRI of a built-in XSD / RDF datatype, shortened to its local name.
    Datatype(String),
}

#[derive(Clone, Copy)]
enum PropKind {
    Object,
    Datatype,
}

/// One property subject, keyed by its full IRI so two distinct IRIs that
/// shorten to the same name stay separate and the structural check can
/// report the name clash instead of silently merging them.
#[derive(Default)]
struct PropInfo {
    name: String,
    kind: Option<PropKind>,
    domains: Vec<String>,
    range: Option<RangeKind>,
}

impl PropInfo {
    /// Object properties become COM relationships; datatype properties
    /// become COM properties. An untyped property is classified by its
    /// range, so a datatype range never becomes a class reference.
    fn is_object(&self) -> bool {
        match self.kind {
            Some(PropKind::Object) => true,
            Some(PropKind::Datatype) => false,
            None => matches!(self.range, Some(RangeKind::Class(_))),
        }
    }
}

pub struct TurtleOwlAdapter;

impl OntologyAdapter for TurtleOwlAdapter {
    fn name(&self) -> &'static str {
        "turtle_owl"
    }

    fn detect(source: &[u8], path_hint: Option<&str>) -> bool {
        // `.shacl.ttl` and `.skos.ttl` are Turtle too, but belong to the
        // SHACL and SKOS adapters, which the registry probes after this one.
        if path_hint.is_some_and(|p| p.ends_with(".shacl.ttl") || p.ends_with(".skos.ttl")) {
            return false;
        }
        if path_hint
            .is_some_and(|p| p.ends_with(".ttl") || p.ends_with(".turtle") || p.ends_with(".owl"))
        {
            return true;
        }
        let text = String::from_utf8_lossy(source);
        text.contains("@prefix") || text.contains("owl:Class") || text.contains("a owl:Class")
    }

    fn parse(source: &[u8]) -> Result<CanonicalOntology> {
        let mut parser = TurtleParser::new(source, None);

        let prefixes: IndexMap<String, String> = IndexMap::new();
        // Classes and properties are keyed by full subject IRI; the COM name
        // (shortened local name) is stored inside the entry.
        let mut classes: IndexMap<String, ClassDef> = IndexMap::new();
        let mut props: IndexMap<String, PropInfo> = IndexMap::new();
        let mut subclass_of: Vec<(String, String)> = Vec::new();

        let mut on_triple =
            |triple: rio_api::model::Triple<'_>| -> std::result::Result<(), TurtleError> {
                let key = subject_key(&triple.subject);
                let subject = subject_name(&triple.subject, &prefixes);
                let predicate = triple.predicate.iri;

                if predicate == RDFS_SUBCLASS_OF {
                    subclass_of.push((key, local_name(&triple.object, &prefixes)));
                } else if predicate == RDFS_DOMAIN {
                    let info = props.entry(key).or_default();
                    if info.name.is_empty() {
                        info.name = subject.clone();
                    }
                    info.domains.push(local_name(&triple.object, &prefixes));
                } else if predicate == RDFS_RANGE {
                    // A datatype range maps to the property's datatype, never
                    // to a relationship `to_class` (which the structural
                    // check would rightly reject as an undeclared class).
                    if let Term::NamedNode(node) = &triple.object {
                        let range = if is_datatype_iri(node.iri) {
                            RangeKind::Datatype(shorten_iri(node.iri, &prefixes))
                        } else {
                            RangeKind::Class(shorten_iri(node.iri, &prefixes))
                        };
                        let info = props.entry(key).or_default();
                        if info.name.is_empty() {
                            info.name = subject.clone();
                        }
                        info.range = Some(range);
                    }
                } else if predicate == RDF_TYPE {
                    let object_iri = match &triple.object {
                        Term::NamedNode(n) => n.iri,
                        _ => "",
                    };
                    if object_iri == OWL_CLASS {
                        classes.entry(key).or_insert(ClassDef {
                            name: subject,
                            iri: Some(triple.subject.to_string()),
                            super_classes: vec![],
                            description: None,
                            irdi: None,
                            exact_mappings: vec![],
                        });
                    } else if object_iri == OWL_OBJECT_PROPERTY {
                        let info = props.entry(key).or_default();
                        if info.name.is_empty() {
                            info.name = subject;
                        }
                        info.kind = Some(PropKind::Object);
                    } else if object_iri == OWL_DATATYPE_PROPERTY {
                        let info = props.entry(key).or_default();
                        if info.name.is_empty() {
                            info.name = subject;
                        }
                        info.kind = Some(PropKind::Datatype);
                    }
                }
                Ok(())
            };
        parser
            .parse_all(&mut on_triple)
            .map_err(|e| OntographiaError::Parse(e.to_string()))?;

        for (child, parent) in subclass_of {
            if let Some(class) = classes.get_mut(&child) {
                class.super_classes.push(parent);
            }
        }

        let mut relationships = Vec::new();
        let mut properties = Vec::new();
        for info in props.into_values() {
            if info.is_object() {
                relationships.push(RelDef {
                    name: info.name,
                    iri: None,
                    from_class: info.domains.first().cloned(),
                    to_class: match &info.range {
                        Some(RangeKind::Class(class)) => Some(class.clone()),
                        _ => None,
                    },
                    direction: RelDirection::Out,
                    properties: vec![],
                });
            } else {
                for owner_class in &info.domains {
                    properties.push(PropertyDef {
                        name: info.name.clone(),
                        iri: None,
                        owner_class: owner_class.clone(),
                        datatype: range_datatype(&info.range),
                        required: false,
                        unique: false,
                        identifier: false,
                        unit: None,
                        irdi: None,
                        exact_mappings: vec![],
                    });
                }
            }
        }

        Ok(CanonicalOntology {
            classes: classes.into_values().collect(),
            relationships,
            properties,
            constraints: vec![],
            namespaces: prefixes,
            source: SourceMetadata {
                format: Some("turtle_owl".into()),
                uri: None,
                version: None,
            },
        })
    }

    fn supported_extensions() -> &'static [&'static str] {
        &[".ttl", ".turtle", ".owl"]
    }
}

fn subject_key(subject: &rio_api::model::Subject<'_>) -> String {
    match subject {
        rio_api::model::Subject::NamedNode(node) => node.iri.to_string(),
        rio_api::model::Subject::BlankNode(b) => format!("_:{}", b.id),
        rio_api::model::Subject::Triple(_) => "_:reified".to_string(),
    }
}

fn subject_name(
    subject: &rio_api::model::Subject<'_>,
    prefixes: &IndexMap<String, String>,
) -> String {
    match subject {
        rio_api::model::Subject::NamedNode(node) => shorten_iri(node.iri, prefixes),
        rio_api::model::Subject::BlankNode(b) => format!("_:{}", b.id),
        rio_api::model::Subject::Triple(_) => "_:reified".to_string(),
    }
}

fn local_name(term: &Term<'_>, prefixes: &IndexMap<String, String>) -> String {
    match term {
        Term::NamedNode(node) => shorten_iri(node.iri, prefixes),
        Term::BlankNode(b) => format!("_:{}", b.id),
        Term::Literal(l) => l.to_string(),
        #[allow(unreachable_patterns)]
        _ => term.to_string(),
    }
}

fn shorten_iri(iri: &str, prefixes: &IndexMap<String, String>) -> String {
    for (prefix, ns) in prefixes {
        if let Some(local) = iri.strip_prefix(ns) {
            return format!("{}:{}", prefix, local);
        }
    }
    if let Some((_, local)) = iri.rsplit_once('#') {
        return local.to_string();
    }
    if let Some((_, local)) = iri.rsplit_once('/') {
        return local.to_string();
    }
    iri.to_string()
}

/// Shared with the other Turtle-based adapters (SAMM): an XSD or RDF
/// built-in datatype IRI.
pub(crate) fn is_datatype_iri(iri: &str) -> bool {
    iri.starts_with(XSD_NS) || iri.starts_with(RDF_NS)
}

fn range_datatype(range: &Option<RangeKind>) -> Datatype {
    match range {
        Some(RangeKind::Datatype(local)) => xsd_datatype(local),
        _ => Datatype::String,
    }
}

/// Shared with the other Turtle-based adapters (SAMM): an XSD datatype local
/// name mapped to the COM datatype.
pub(crate) fn xsd_datatype(local: &str) -> Datatype {
    match local {
        "integer" | "int" | "long" | "short" | "byte" | "nonNegativeInteger"
        | "nonPositiveInteger" | "positiveInteger" | "negativeInteger" | "unsignedLong"
        | "unsignedInt" | "unsignedShort" | "unsignedByte" => Datatype::Integer,
        "float" | "double" | "decimal" => Datatype::Float,
        "boolean" => Datatype::Boolean,
        "date" => Datatype::Date,
        "dateTime" | "dateTimeStamp" => Datatype::DateTime,
        "anyURI" => Datatype::Iri,
        _ => Datatype::String,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_turtle_owl() {
        let ttl = include_str!("../../../examples/manufacturing.owl.ttl");
        let ont = TurtleOwlAdapter::parse(ttl.as_bytes()).unwrap();
        assert!(ont.classes.iter().any(|c| c.name == "Product"));
    }

    /// Datatype ranges map to property datatypes, not to relationships with
    /// an undeclared `string` / `integer` to_class (issue #186).
    #[test]
    fn datatype_ranges_map_to_properties_not_relationships() {
        let ttl = include_str!("../../../examples/manufacturing.owl.ttl");
        let ont = TurtleOwlAdapter::parse(ttl.as_bytes()).unwrap();

        for name in ["sku", "part_number", "lead_time_days", "name"] {
            assert!(
                !ont.relationships.iter().any(|r| r.name == name),
                "{name} must not be a relationship"
            );
        }
        assert!(
            !ont.relationships
                .iter()
                .any(|r| matches!(&r.to_class, Some(to) if to == "string" || to == "integer")),
            "datatype ranges must not leak into relationship to_class"
        );
        assert_eq!(
            ont.relationships
                .iter()
                .map(|r| r.name.as_str())
                .collect::<Vec<_>>(),
            vec![
                "has_part",
                "has_sub_part",
                "supplied_by",
                "located_at",
                "produced_on",
                "contains_part",
                "has_defect"
            ]
        );

        // The range datatype is preserved on the property instead of being
        // lost to a hardcoded String.
        let lead_time = ont
            .properties
            .iter()
            .find(|p| p.name == "lead_time_days" && p.owner_class == "Part")
            .unwrap();
        assert_eq!(lead_time.datatype, Datatype::Integer);
        let sku = ont
            .properties
            .iter()
            .find(|p| p.name == "sku" && p.owner_class == "Product")
            .unwrap();
        assert_eq!(sku.datatype, Datatype::String);
    }

    /// An untyped property with an XSD range classifies as a datatype
    /// property; an untyped property with a class range stays a relationship.
    #[test]
    fn untyped_property_classified_by_range() {
        let ttl = "\
@prefix ex: <http://example.org/ontographia/check#> .
@prefix owl: <http://www.w3.org/2002/07/owl#> .
@prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> .
@prefix xsd: <http://www.w3.org/2001/XMLSchema#> .

ex:A a owl:Class .
ex:B a owl:Class .

ex:knows a owl:ObjectProperty ;
    rdfs:domain ex:A ;
    rdfs:range ex:B .

ex:count rdfs:domain ex:A ;
    rdfs:range xsd:integer .

ex:friend rdfs:domain ex:A ;
    rdfs:range ex:B .
";
        let ont = TurtleOwlAdapter::parse(ttl.as_bytes()).unwrap();

        let rel_names: Vec<&str> = ont.relationships.iter().map(|r| r.name.as_str()).collect();
        assert!(rel_names.contains(&"knows"));
        assert!(rel_names.contains(&"friend"));
        assert!(!rel_names.contains(&"count"), "xsd range must not relate");

        let count = ont.properties.iter().find(|p| p.name == "count").unwrap();
        assert_eq!(count.owner_class, "A");
        assert_eq!(count.datatype, Datatype::Integer);

        let friend = ont
            .relationships
            .iter()
            .find(|r| r.name == "friend")
            .unwrap();
        assert_eq!(friend.from_class.as_deref(), Some("A"));
        assert_eq!(friend.to_class.as_deref(), Some("B"));
    }

    /// Two distinct IRIs with the same local name stay two COM entities, so
    /// the structural check (run by the registry) reports the clash instead
    /// of silently merging them.
    #[test]
    fn same_local_name_does_not_silently_merge() {
        let ttl = "\
@prefix ex: <http://example.org/ontographia/check#> .
@prefix owl: <http://www.w3.org/2002/07/owl#> .
@prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> .

ex:A a owl:Class .
ex:B a owl:Class .

ex:linked a owl:ObjectProperty ;
    rdfs:domain ex:A ;
    rdfs:range ex:B .

<http://example.org/ontographia/other#linked> a owl:ObjectProperty ;
    rdfs:domain ex:B ;
    rdfs:range ex:A .

ex:Widget a owl:Class .
<http://example.org/ontographia/other#Widget> a owl:Class .
";
        let ont = TurtleOwlAdapter::parse(ttl.as_bytes()).unwrap();
        assert_eq!(ont.classes.iter().filter(|c| c.name == "Widget").count(), 2);
        assert_eq!(
            ont.relationships
                .iter()
                .filter(|r| r.name == "linked")
                .count(),
            2
        );
        // The two `linked` properties keep their own endpoints instead of
        // the previous first-domain / last-range mix.
        let linked: Vec<&RelDef> = ont
            .relationships
            .iter()
            .filter(|r| r.name == "linked")
            .collect();
        assert_eq!(linked[0].from_class.as_deref(), Some("A"));
        assert_eq!(linked[0].to_class.as_deref(), Some("B"));
        assert_eq!(linked[1].from_class.as_deref(), Some("B"));
        assert_eq!(linked[1].to_class.as_deref(), Some("A"));
    }
}
