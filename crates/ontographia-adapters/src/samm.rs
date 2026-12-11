//! SAMM (Semantic Aspect Meta Model) Aspect Model adapter (issue #200).
//!
//! SAMM Aspect Models are Turtle documents built from the SAMM vocabularies
//! (`urn:samm:org.eclipse.esmf.samm:meta-model:<version>#`,
//! `urn:samm:org.eclipse.esmf.samm:characteristic:<version>#`) instead of
//! `owl:Class`, `sh:NodeShape` or `skos:Concept`. Detection is content
//! based: a file belongs to this adapter only when the meta-model namespace
//! appears in the source, so a `.ttl` path hint alone never claims a file and
//! OWL/SHACL/SKOS Turtle keeps its own adapter. The registry probes this
//! adapter before the Turtle/OWL one. Only standard SAMM terms are
//! interpreted — no vocabulary of a specific model, industry or data space.
//!
//! # Supported subset
//!
//! | SAMM construct | COM mapping |
//! |---|---|
//! | `samm:Aspect`, `samm:Entity` | class named after the IRI local name, in declaration order |
//! | `samm:properties` collection of an Aspect/Entity | class members; an item is a `samm:Property` IRI or a blank node `[ samm:property … ; samm:optional true ]` |
//! | `samm:Property` with a scalar characteristic | property of the owning class |
//! | characteristic resolving to a declared class (`samm-c:SingleEntity`, a collection characteristic, or any characteristic whose `samm:dataType` is a declared `samm:Aspect`/`samm:Entity`) | relationship from the owning class to that class |
//! | `samm-c:Enumeration` / `samm-c:State` `samm-c:values` | property plus an allowed-values [`ConstraintKind::In`] constraint (COM has no dedicated enum field, so none is invented) |
//! | `samm:optional true` | `required: false`, honored on the property-list item and, as a fallback, on the `samm:Property` declaration |
//!
//! Scalar characteristics map to COM datatypes exactly like the Turtle/OWL
//! adapter maps `rdfs:range` datatypes:
//! - `samm-c:Text`, `samm-c:Locale`, `samm-c:Language` → String;
//!   `samm-c:Boolean` → Boolean; `samm-c:Timestamp` → DateTime;
//!   `samm-c:UnitReference` → Iri; `samm-c:Code` → its `samm:dataType`;
//! - a custom `a samm:Characteristic`, `samm-c:Enumeration`/`samm-c:State`,
//!   or a collection characteristic (`samm-c:Collection`, `samm-c:List`,
//!   `samm-c:Set`, `samm-c:SortedSet`) whose `samm:dataType` is an XSD/RDF
//!   datatype → that datatype (a collection of scalars stays one property);
//! - a collection characteristic may instead declare
//!   `samm-c:elementCharacteristic`, resolved recursively (an anonymous
//!   characteristic written as a blank node works the same way).
//!
//! # Decisions
//!
//! - **Operations are not mapped.** `samm:Operation` describes a service
//!   call, not graph structure, so operations — and the properties reachable
//!   only through their `samm:input`/`samm:output` — are skipped explicitly;
//!   operation names never become classes or relationships.
//! - **Relationship naming.** One `samm:Property` can be shared by several
//!   classes, but COM allows one relationship per name. A property used by
//!   exactly one class maps to a relationship named after the property local
//!   name; a property used by several classes maps to one relationship per
//!   class, named `{property}_{source class}` (e.g. `priceInfos_Invoice`), so
//!   every (source class, property) pair keeps its own edge and the name is
//!   derivable without reading the file. Generated names are never merged
//!   silently: the registry-wide `validate_structure` reports duplicates.
//! - **Ignored (non-structural):** `samm:preferredName`, `samm:description`,
//!   `samm:exampleValue`, `samm:see`, `samm:unit`, `samm:payloadName`,
//!   `samm:notInPayload`.
//!
//! # Failures (never a silent partial load)
//!
//! - malformed Turtle, or 0 classes (no `samm:Aspect`/`samm:Entity`);
//! - a property referencing an entity that is not declared — the error names
//!   the property and the entity;
//! - `samm:AbstractEntity`, `samm:extends`, a non-empty `samm:events`
//!   collection, `samm-c:Either`, `samm-c:StructuredValue`, `samm-c:Trait`
//!   and any other characteristic outside the subset above — the error names
//!   the construct and the affected subject;
//! - a class listing an undeclared property, a used property without
//!   `samm:characteristic`, an undeclared characteristic, or a single-valued
//!   SAMM predicate declared more than once.

use indexmap::IndexMap;
use ontographia_core::com::{
    CanonicalOntology, ClassDef, Constraint, ConstraintKind, Datatype, PropertyDef, RelDef,
    RelDirection, SourceMetadata,
};
use ontographia_core::error::{OntographiaError, Result};
use rio_api::model::{Literal, Subject, Term, Triple};
use rio_api::parser::TriplesParser;
use rio_turtle::{TurtleError, TurtleParser};

use crate::registry::OntologyAdapter;
use crate::turtle_owl::{is_datatype_iri, xsd_datatype};

const SAMM_META_NS: &str = "urn:samm:org.eclipse.esmf.samm:meta-model:";
const SAMM_CHAR_NS: &str = "urn:samm:org.eclipse.esmf.samm:characteristic:";
const RDF_TYPE: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#type";
const RDF_FIRST: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#first";
const RDF_REST: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#rest";
const RDF_NIL: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#nil";

/// Local name of a SAMM IRI: everything after the last `#`. SAMM namespaces
/// are URNs ending in `#`, so this is version-agnostic.
fn local_name(iri: &str) -> &str {
    iri.rsplit_once('#').map(|(_, local)| local).unwrap_or(iri)
}

/// Local name of a meta-model term, or `None` outside the namespace
/// (`Some("Aspect")` for `urn:samm:org.eclipse.esmf.samm:meta-model:2.1.0#Aspect`).
fn samm_meta_local(iri: &str) -> Option<&str> {
    iri.strip_prefix(SAMM_META_NS).map(local_name)
}

/// Local name of a characteristic-namespace term, version-agnostic.
fn samm_char_local(iri: &str) -> Option<&str> {
    iri.strip_prefix(SAMM_CHAR_NS).map(local_name)
}

fn key_of_iri(iri: &str) -> String {
    format!("<{iri}>")
}

fn unsupported(subject: &str, construct: &str) -> OntographiaError {
    OntographiaError::Validation(format!(
        "unsupported SAMM construct '{construct}' on '{subject}'"
    ))
}

// --- Parsed graph ----------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
enum Node {
    Iri(String),
    Blank(String),
    Literal { value: String, datatype: String },
}

impl Node {
    /// Stable key under which a subject is indexed.
    fn key(&self) -> String {
        match self {
            Node::Iri(iri) => key_of_iri(iri),
            Node::Blank(id) => format!("_:{id}"),
            Node::Literal { .. } => String::new(),
        }
    }

    fn iri(&self) -> Option<&str> {
        match self {
            Node::Iri(iri) => Some(iri),
            _ => None,
        }
    }

    /// Human-facing name used in error messages.
    fn display(&self) -> &str {
        match self {
            Node::Iri(iri) => local_name(iri),
            Node::Blank(id) => id,
            Node::Literal { value, .. } => value,
        }
    }
}

struct OwnedTriple {
    subject: Node,
    predicate: String,
    object: Node,
}

/// All triples of the file, deduplicated (an RDF graph is a set of triples,
/// and Aspect Models may repeat a declaration verbatim) and indexed by
/// subject key.
#[derive(Default)]
struct Graph {
    triples: Vec<OwnedTriple>,
    by_subject: IndexMap<String, Vec<usize>>,
}

impl Graph {
    fn push(&mut self, triple: OwnedTriple) {
        let subject_key = triple.subject.key();
        if let Some(indices) = self.by_subject.get(&subject_key) {
            if indices.iter().any(|&i| {
                self.triples[i].predicate == triple.predicate
                    && self.triples[i].object == triple.object
            }) {
                return;
            }
        }
        let index = self.triples.len();
        self.triples.push(triple);
        self.by_subject.entry(subject_key).or_default().push(index);
    }

    fn objects_matching(&self, subject_key: &str, matches: impl Fn(&str) -> bool) -> Vec<&Node> {
        self.by_subject
            .get(subject_key)
            .map(|indices| {
                indices
                    .iter()
                    .filter_map(|&i| {
                        matches(&self.triples[i].predicate).then_some(&self.triples[i].object)
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The one object of (`subject`, predicate). Two different objects are an
    /// error instead of a silent pick, because the dropped one would lose
    /// structure.
    fn single_object_matching<'a>(
        &'a self,
        subject_key: &str,
        label: &str,
        owner: &str,
        matches: impl Fn(&str) -> bool,
    ) -> Result<Option<&'a Node>> {
        let objects = self.objects_matching(subject_key, matches);
        match objects.as_slice() {
            [] => Ok(None),
            [only] => Ok(Some(only)),
            _ => Err(OntographiaError::Validation(format!(
                "'{owner}' declares {label} more than once"
            ))),
        }
    }

    /// Single `samm:<local>` predicate object of a subject.
    fn meta_single<'a>(
        &'a self,
        subject_key: &str,
        local: &str,
        owner: &str,
    ) -> Result<Option<&'a Node>> {
        self.single_object_matching(subject_key, &format!("samm:{local}"), owner, |p| {
            samm_meta_local(p) == Some(local)
        })
    }

    /// Single `samm-c:<local>` predicate object of a subject.
    fn char_single<'a>(
        &'a self,
        subject_key: &str,
        local: &str,
        owner: &str,
    ) -> Result<Option<&'a Node>> {
        self.single_object_matching(subject_key, &format!("samm-c:{local}"), owner, |p| {
            samm_char_local(p) == Some(local)
        })
    }
}

fn parse_graph(source: &[u8]) -> Result<Graph> {
    let mut parser = TurtleParser::new(source, None);
    let mut graph = Graph::default();
    let mut rdf_star = false;
    let mut on_triple = |triple: Triple<'_>| -> std::result::Result<(), TurtleError> {
        let (subject, star) = subject_node(triple.subject);
        rdf_star |= star;
        let (object, star) = term_node(triple.object);
        rdf_star |= star;
        graph.push(OwnedTriple {
            subject,
            predicate: triple.predicate.iri.to_string(),
            object,
        });
        Ok(())
    };
    parser
        .parse_all(&mut on_triple)
        .map_err(|e| OntographiaError::Parse(e.to_string()))?;
    if rdf_star {
        return Err(OntographiaError::Validation(
            "SAMM aspect models with RDF-star terms are outside the supported subset".into(),
        ));
    }
    Ok(graph)
}

fn subject_node(subject: Subject<'_>) -> (Node, bool) {
    match subject {
        Subject::NamedNode(n) => (Node::Iri(n.iri.to_string()), false),
        Subject::BlankNode(b) => (Node::Blank(b.id.to_string()), false),
        Subject::Triple(_) => (Node::Blank("rdf-star".into()), true),
    }
}

fn term_node(term: Term<'_>) -> (Node, bool) {
    match term {
        Term::NamedNode(n) => (Node::Iri(n.iri.to_string()), false),
        Term::BlankNode(b) => (Node::Blank(b.id.to_string()), false),
        Term::Literal(l) => (
            Node::Literal {
                value: literal_value(l).to_string(),
                datatype: literal_datatype(l).to_string(),
            },
            false,
        ),
        Term::Triple(_) => (Node::Blank("rdf-star".into()), true),
    }
}

fn literal_value(literal: Literal<'_>) -> &str {
    match literal {
        Literal::Simple { value } => value,
        Literal::LanguageTaggedString { value, .. } => value,
        Literal::Typed { value, .. } => value,
    }
}

fn literal_datatype(literal: Literal<'_>) -> &str {
    match literal {
        Literal::Simple { .. } => "http://www.w3.org/2001/XMLSchema#string",
        Literal::LanguageTaggedString { .. } => {
            "http://www.w3.org/1999/02/22-rdf-syntax-ns#langString"
        }
        Literal::Typed { datatype, .. } => datatype.iri,
    }
}

fn malformed(owner: &str) -> OntographiaError {
    OntographiaError::Validation(format!("malformed RDF collection in {owner}"))
}

/// Items of the RDF collection starting at `head`; `()` (rdf:nil) is empty.
fn collection_items<'a>(graph: &'a Graph, head: &Node, owner: &str) -> Result<Vec<&'a Node>> {
    let mut items = Vec::new();
    let mut current = head.clone();
    let mut visited = vec![head.key()];
    loop {
        match &current {
            Node::Iri(iri) if iri == RDF_NIL => return Ok(items),
            Node::Blank(_) => {
                let key = current.key();
                let first = graph
                    .single_object_matching(&key, "rdf:first", owner, |p| p == RDF_FIRST)?
                    .ok_or_else(|| malformed(owner))?;
                items.push(first);
                let rest = graph
                    .single_object_matching(&key, "rdf:rest", owner, |p| p == RDF_REST)?
                    .ok_or_else(|| malformed(owner))?;
                let rest_key = rest.key();
                if visited.contains(&rest_key) {
                    return Err(OntographiaError::Validation(format!(
                        "cycle in the RDF collection in {owner}"
                    )));
                }
                visited.push(rest_key);
                current = rest.clone();
            }
            _ => return Err(malformed(owner)),
        }
    }
}

// --- Classified model ------------------------------------------------------

/// One declared class (`samm:Aspect` or `samm:Entity`): both map to a COM
/// class, so only the declaration IRI is kept.
struct ClassInfo {
    iri: String,
}

struct PropEntry {
    /// Local name of the property IRI, used in COM and error messages.
    name: String,
    characteristic: Option<Node>,
    /// `samm:optional true` on the declaration (fallback when the
    /// property-list item does not set it).
    optional: bool,
}

struct CharEntry {
    /// Display name used in error messages.
    name: String,
    kind: CharKind,
}

#[derive(Clone)]
enum CharKind {
    /// Standard characteristic with a fixed scalar datatype.
    FixedScalar(Datatype),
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
    /// or an unknown samm-c term); fails load when a property uses it.
    Unsupported(String),
}

/// Kind of a standard characteristic namespace term.
fn standard_kind(local: &str) -> CharKind {
    match local {
        "Text" | "Locale" | "Language" => CharKind::FixedScalar(Datatype::String),
        "Boolean" => CharKind::FixedScalar(Datatype::Boolean),
        "Timestamp" => CharKind::FixedScalar(Datatype::DateTime),
        "UnitReference" => CharKind::FixedScalar(Datatype::Iri),
        "Code" => CharKind::Code,
        "Enumeration" | "State" => CharKind::Enumeration,
        "SingleEntity" => CharKind::SingleEntity,
        "Collection" | "List" | "Set" | "SortedSet" => CharKind::Collection,
        _ => CharKind::Unsupported(format!("samm-c:{local}")),
    }
}

#[derive(Default)]
struct Model {
    /// Keyed by subject key; `ClassInfo::iri` is the declaration IRI.
    classes: IndexMap<String, ClassInfo>,
    properties: IndexMap<String, PropEntry>,
    characteristics: IndexMap<String, CharEntry>,
}

fn classify(graph: &Graph) -> Result<Model> {
    let mut model = Model::default();

    for triple in &graph.triples {
        if triple.predicate == RDF_TYPE {
            let Some(type_iri) = triple.object.iri() else {
                continue;
            };
            let subject = triple.subject.display().to_string();
            if let Some(local) = samm_meta_local(type_iri) {
                match local {
                    "Aspect" | "Entity" => {
                        let Some(iri) = triple.subject.iri() else {
                            return Err(OntographiaError::Validation(format!(
                                "samm:{local} declarations must be named IRIs, found the blank node \
                                 '{subject}'"
                            )));
                        };
                        model.classes.insert(
                            key_of_iri(iri),
                            ClassInfo {
                                iri: iri.to_string(),
                            },
                        );
                    }
                    "Property" => {
                        model
                            .properties
                            .entry(triple.subject.key())
                            .or_insert_with(|| PropEntry {
                                name: subject.clone(),
                                characteristic: None,
                                optional: false,
                            });
                    }
                    "Characteristic" => {
                        model.characteristics.insert(
                            triple.subject.key(),
                            CharEntry {
                                name: subject,
                                kind: CharKind::Generic,
                            },
                        );
                    }
                    "AbstractEntity" | "Event" => {
                        return Err(unsupported(&subject, &format!("samm:{local}")));
                    }
                    // Operations are skipped by design; other meta-model
                    // terms (samm:Unit, …) are non-structural.
                    _ => {}
                }
            } else if let Some(local) = samm_char_local(type_iri) {
                model.characteristics.insert(
                    triple.subject.key(),
                    CharEntry {
                        name: subject,
                        kind: standard_kind(local),
                    },
                );
            }
        } else if samm_meta_local(&triple.predicate) == Some("extends") {
            return Err(unsupported(triple.subject.display(), "samm:extends"));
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

    Ok(model)
}

// --- Characteristic resolution ---------------------------------------------

enum Resolved {
    Scalar {
        datatype: Datatype,
        allowed: Option<Vec<serde_json::Value>>,
    },
    Entity {
        class_iri: String,
    },
}

fn resolve_characteristic(
    graph: &Graph,
    model: &Model,
    node: &Node,
    property_name: &str,
    path: &mut Vec<String>,
) -> Result<Resolved> {
    let key = node.key();
    if path.iter().any(|visited| visited == &key) {
        return Err(OntographiaError::Validation(format!(
            "recursive characteristic chain at '{}' (used by samm:Property '{property_name}')",
            node.display()
        )));
    }
    path.push(key);
    let resolved = resolve_node(graph, model, node, property_name, path);
    path.pop();
    resolved
}

fn resolve_node(
    graph: &Graph,
    model: &Model,
    node: &Node,
    property_name: &str,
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
            "samm:Property '{property_name}' references characteristic '{}' which is not declared",
            node.display()
        )));
    };
    let name = model
        .characteristics
        .get(&key)
        .map(|entry| entry.name.clone())
        .unwrap_or_else(|| node.display().to_string());
    resolve_kind(graph, model, &kind, &name, &key, property_name, path)
}

/// Resolve one declared characteristic. `path` guards against recursive
/// characteristic chains (`samm-c:elementCharacteristic` cycles).
fn resolve_kind(
    graph: &Graph,
    model: &Model,
    kind: &CharKind,
    name: &str,
    subject_key: &str,
    property_name: &str,
    path: &mut Vec<String>,
) -> Result<Resolved> {
    match kind {
        CharKind::FixedScalar(datatype) => Ok(Resolved::Scalar {
            datatype: datatype.clone(),
            allowed: None,
        }),
        CharKind::Code => {
            let datatype_iri = xsd_datatype_iri(graph, subject_key, name, property_name)?;
            Ok(Resolved::Scalar {
                datatype: xsd_datatype(local_name(&datatype_iri)),
                allowed: None,
            })
        }
        CharKind::Enumeration => {
            let datatype_iri = xsd_datatype_iri(graph, subject_key, name, property_name)?;
            let allowed = enum_values(graph, subject_key, name, property_name, &datatype_iri)?;
            Ok(Resolved::Scalar {
                datatype: xsd_datatype(local_name(&datatype_iri)),
                allowed: Some(allowed),
            })
        }
        CharKind::SingleEntity => {
            let Some(datatype) = graph.meta_single(subject_key, "dataType", name)? else {
                return Err(OntographiaError::Validation(format!(
                    "samm-c:SingleEntity '{name}' (used by samm:Property '{property_name}') has \
                     no samm:dataType"
                )));
            };
            entity_target(model, datatype, property_name)
        }
        CharKind::Collection => {
            if let Some(element) = graph.char_single(subject_key, "elementCharacteristic", name)? {
                resolve_characteristic(graph, model, element, property_name, path)
            } else if let Some(datatype) = graph.meta_single(subject_key, "dataType", name)? {
                scalar_or_entity(model, datatype, property_name)
            } else {
                Err(OntographiaError::Validation(format!(
                    "collection characteristic '{name}' (used by samm:Property '{property_name}') \
                     has neither samm:dataType nor samm-c:elementCharacteristic"
                )))
            }
        }
        CharKind::Generic => {
            let Some(datatype) = graph.meta_single(subject_key, "dataType", name)? else {
                return Err(OntographiaError::Validation(format!(
                    "samm:Characteristic '{name}' (used by samm:Property '{property_name}') has no \
                     samm:dataType"
                )));
            };
            scalar_or_entity(model, datatype, property_name)
        }
        CharKind::Unsupported(what) => Err(OntographiaError::Validation(format!(
            "samm:Property '{property_name}' uses characteristic '{what}' which is outside the \
             supported subset"
        ))),
    }
}

/// An XSD/RDF `samm:dataType` of a characteristic, as a full IRI.
fn xsd_datatype_iri(
    graph: &Graph,
    subject_key: &str,
    char_name: &str,
    property_name: &str,
) -> Result<String> {
    let Some(datatype) = graph.meta_single(subject_key, "dataType", char_name)? else {
        return Err(OntographiaError::Validation(format!(
            "characteristic '{char_name}' (used by samm:Property '{property_name}') has no \
             samm:dataType"
        )));
    };
    let Some(iri) = datatype.iri() else {
        return Err(OntographiaError::Validation(format!(
            "characteristic '{char_name}' (used by samm:Property '{property_name}') has a \
             non-IRI samm:dataType"
        )));
    };
    if !is_datatype_iri(iri) {
        return Err(OntographiaError::Validation(format!(
            "characteristic '{char_name}' (used by samm:Property '{property_name}') must declare \
             an xsd/rdf datatype in samm:dataType, found '{}'",
            local_name(iri)
        )));
    }
    Ok(iri.to_string())
}

/// A `samm:dataType` that is either a scalar datatype or a declared class.
fn scalar_or_entity(model: &Model, datatype: &Node, property_name: &str) -> Result<Resolved> {
    match datatype.iri() {
        Some(iri) if is_datatype_iri(iri) => Ok(Resolved::Scalar {
            datatype: xsd_datatype(local_name(iri)),
            allowed: None,
        }),
        _ => entity_target(model, datatype, property_name),
    }
}

/// A `samm:dataType` that must be a declared `samm:Aspect`/`samm:Entity`.
fn entity_target(model: &Model, datatype: &Node, property_name: &str) -> Result<Resolved> {
    let Some(iri) = datatype.iri() else {
        return Err(OntographiaError::Validation(format!(
            "samm:Property '{property_name}' references entity '{}' that is not declared in the \
             aspect model",
            datatype.display()
        )));
    };
    if is_datatype_iri(iri) {
        return Err(OntographiaError::Validation(format!(
            "samm:Property '{property_name}' expects a samm:Entity in samm:dataType, found the \
             xsd/rdf datatype '{}'",
            local_name(iri)
        )));
    }
    if model.classes.contains_key(&key_of_iri(iri)) {
        Ok(Resolved::Entity {
            class_iri: iri.to_string(),
        })
    } else {
        Err(OntographiaError::Validation(format!(
            "samm:Property '{property_name}' references entity '{}' that is not declared in the \
             aspect model",
            local_name(iri)
        )))
    }
}

fn enum_values(
    graph: &Graph,
    subject_key: &str,
    char_name: &str,
    property_name: &str,
    datatype_iri: &str,
) -> Result<Vec<serde_json::Value>> {
    let Some(head) = graph.char_single(subject_key, "values", char_name)? else {
        return Err(OntographiaError::Validation(format!(
            "samm-c:Enumeration '{char_name}' (used by samm:Property '{property_name}') has no \
             samm-c:values"
        )));
    };
    let owner = format!("samm-c:values of '{char_name}'");
    let items = collection_items(graph, head, &owner)?;
    items
        .iter()
        .map(|item| literal_json(item, datatype_iri, &owner))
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

// --- COM assembly ----------------------------------------------------------

pub struct SammAdapter;

impl OntologyAdapter for SammAdapter {
    fn name(&self) -> &'static str {
        "samm"
    }

    /// Content based: the SAMM meta-model namespace must appear in the
    /// source. The path hint is deliberately ignored — a `.ttl` name alone
    /// never claims a file for this adapter.
    fn detect(source: &[u8], _path_hint: Option<&str>) -> bool {
        String::from_utf8_lossy(source).contains(SAMM_META_NS)
    }

    fn parse(source: &[u8]) -> Result<CanonicalOntology> {
        let graph = parse_graph(source)?;
        let model = classify(&graph)?;
        build_ontology(&graph, &model)
    }

    fn supported_extensions() -> &'static [&'static str] {
        &[".ttl"]
    }
}

fn build_ontology(graph: &Graph, model: &Model) -> Result<CanonicalOntology> {
    if model.classes.is_empty() {
        return Err(OntographiaError::Validation(
            "SAMM aspect model declares no samm:Aspect or samm:Entity (0 classes)".into(),
        ));
    }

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
            let resolved =
                resolve_characteristic(graph, model, characteristic, &prop_name, &mut path)?;
            match resolved {
                Resolved::Scalar { datatype, allowed } => {
                    properties.push(PropertyDef {
                        name: prop_name.clone(),
                        iri: Some(prop_iri.clone()),
                        owner_class: class_name.clone(),
                        datatype,
                        // The item's samm:optional wins over the declaration's.
                        required: !(item_optional || entry.optional),
                        unique: false,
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

    // One relationship per (property, source class). A property shared by
    // several classes gets a deterministic per-source name; see the module
    // documentation.
    let mut use_count: IndexMap<String, usize> = IndexMap::new();
    for (prop_iri, _, _) in &entity_uses {
        *use_count.entry(prop_iri.clone()).or_insert(0) += 1;
    }
    let mut relationships = Vec::new();
    for (prop_iri, class_iri, entity_iri) in entity_uses {
        let prop_name = local_name(&prop_iri);
        let name = if use_count.get(&prop_iri) == Some(&1) {
            prop_name.to_string()
        } else {
            format!("{}_{}", prop_name, local_name(&class_iri))
        };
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Neutral example model: standard SAMM 2.1.0 namespaces only.
    const HEADER: &str = "\
@prefix : <urn:samm:com.example:1.0.0#> .
@prefix samm: <urn:samm:org.eclipse.esmf.samm:meta-model:2.1.0#> .
@prefix samm-c: <urn:samm:org.eclipse.esmf.samm:characteristic:2.1.0#> .
@prefix xsd: <http://www.w3.org/2001/XMLSchema#> .
";

    fn parse(ttl: &str) -> Result<CanonicalOntology> {
        SammAdapter::parse(ttl.as_bytes())
    }

    fn err(ttl: &str) -> String {
        parse(ttl).unwrap_err().to_string()
    }

    #[test]
    fn detect_is_content_based_not_path_based() {
        let ttl = format!("{HEADER}:M a samm:Aspect .");
        // A SAMM file is detected by its content whatever the path is.
        for path in [Some("model.ttl"), Some("model.owl"), None] {
            assert!(SammAdapter::detect(ttl.as_bytes(), path), "{path:?}");
        }
        // A `.ttl` path alone never claims a plain OWL file.
        let owl = "@prefix owl: <http://www.w3.org/2002/07/owl#> .\n\
                   ex:Thing a owl:Class .";
        assert!(!SammAdapter::detect(owl.as_bytes(), Some("model.ttl")));
    }

    #[test]
    fn aspect_and_entity_map_to_classes_with_scalar_datatypes() {
        let ttl = format!(
            "{HEADER}\
:code a samm:Property ; samm:characteristic :CodeChar .
:CodeChar a samm-c:Code ; samm:dataType xsd:string .
:flag a samm:Property ; samm:characteristic samm-c:Boolean .
:when a samm:Property ; samm:characteristic samm-c:Timestamp .
:score a samm:Property ; samm:characteristic :DoubleChar .
:DoubleChar a samm:Characteristic ; samm:dataType xsd:double .
:Note a samm:Entity ;
    samm:properties ( :code :flag [ samm:property :when ; samm:optional true ] ) .
:M a samm:Aspect ;
    samm:properties ( :score ) .
"
        );
        let ont = parse(&ttl).unwrap();
        ont.validate_structure().unwrap();
        assert_eq!(ont.source.format.as_deref(), Some("samm"));
        let names: Vec<&str> = ont.classes.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, vec!["Note", "M"]);

        let datatype_of = |class: &str, name: &str| {
            ont.properties
                .iter()
                .find(|p| p.owner_class == class && p.name == name)
                .unwrap_or_else(|| panic!("{class}.{name} missing"))
                .datatype
                .clone()
        };
        assert_eq!(datatype_of("Note", "code"), Datatype::String);
        assert_eq!(datatype_of("Note", "flag"), Datatype::Boolean);
        assert_eq!(datatype_of("Note", "when"), Datatype::DateTime);
        assert_eq!(datatype_of("M", "score"), Datatype::Float);

        let required = |class: &str, name: &str| {
            ont.properties
                .iter()
                .find(|p| p.owner_class == class && p.name == name)
                .unwrap()
                .required
        };
        assert!(required("Note", "code"));
        assert!(
            !required("Note", "when"),
            "samm:optional must relax required"
        );
    }

    #[test]
    fn declaration_level_optional_is_a_fallback() {
        let ttl = format!(
            "{HEADER}\
:tag a samm:Property ; samm:optional true ; samm:characteristic samm-c:Text .
:M a samm:Aspect ; samm:properties ( :tag ) .
"
        );
        let ont = parse(&ttl).unwrap();
        let tag = &ont.properties[0];
        assert_eq!(tag.owner_class, "M");
        assert!(
            !tag.required,
            "declaration samm:optional must relax required"
        );
    }

    #[test]
    fn entity_valued_characteristics_become_relationships() {
        let ttl = format!(
            "{HEADER}\
:Line a samm:Entity ; samm:properties ( ) .
:Single a samm-c:SingleEntity ; samm:dataType :Line .
:Lines a samm-c:List ; samm:dataType :Line .
:ViaElement a samm-c:Collection ; samm-c:elementCharacteristic :Single .
:ViaGeneric a samm:Characteristic ; samm:dataType :Line .
:owner a samm:Property ; samm:characteristic :Single .
:listed a samm:Property ; samm:characteristic :Lines .
:elemented a samm:Property ; samm:characteristic :ViaElement .
:generic a samm:Property ; samm:characteristic :ViaGeneric .

:Doc a samm:Entity ;
    samm:properties ( :owner :listed [ samm:property :elemented ] :generic ) .
"
        );
        let ont = parse(&ttl).unwrap();
        ont.validate_structure().unwrap();
        assert!(ont.properties.is_empty(), "{:?}", ont.properties);
        for name in ["owner", "listed", "elemented", "generic"] {
            let rel = ont
                .relationships
                .iter()
                .find(|r| r.name == name)
                .unwrap_or_else(|| panic!("relationship '{name}' missing"));
            assert_eq!(rel.from_class.as_deref(), Some("Doc"));
            assert_eq!(rel.to_class.as_deref(), Some("Line"));
        }
    }

    /// A property shared by several classes keeps one edge per source class,
    /// named `{property}_{source class}`; a single-use property keeps its
    /// plain local name.
    #[test]
    fn shared_entity_property_is_disambiguated_per_source_class() {
        let ttl = format!(
            "{HEADER}\
:Item a samm:Entity ; samm:properties ( ) .
:Items a samm-c:List ; samm:dataType :Item .
:items a samm:Property ; samm:characteristic :Items .
:onlyHere a samm:Property ; samm:characteristic :Items .
:A a samm:Entity ; samm:properties ( :items ) .
:B a samm:Entity ; samm:properties ( :items :onlyHere ) .
"
        );
        let ont = parse(&ttl).unwrap();
        ont.validate_structure().unwrap();
        let rel = |name: &str| ont.relationships.iter().find(|r| r.name == name);
        assert_eq!(rel("items_A").unwrap().from_class.as_deref(), Some("A"));
        assert_eq!(rel("items_A").unwrap().to_class.as_deref(), Some("Item"));
        assert_eq!(rel("items_B").unwrap().from_class.as_deref(), Some("B"));
        assert!(
            rel("items").is_none(),
            "the bare shared name must not exist"
        );
        assert_eq!(rel("onlyHere").unwrap().from_class.as_deref(), Some("B"));
    }

    #[test]
    fn enumeration_values_become_allowed_values_constraints() {
        let ttl = format!(
            "{HEADER}\
:State a samm-c:Enumeration ; samm:dataType xsd:string ;
    samm-c:values ( \"NEW\" \"DONE\" ) .
:Level a samm-c:Enumeration ; samm:dataType xsd:int ;
    samm-c:values ( \"1\"^^xsd:int \"2\"^^xsd:int ) .
:state a samm:Property ; samm:characteristic :State .
:level a samm:Property ; samm:characteristic :Level .
:M a samm:Aspect ; samm:properties ( :state :level ) .
"
        );
        let ont = parse(&ttl).unwrap();
        ont.validate_structure().unwrap();

        let level = ont
            .properties
            .iter()
            .find(|p| p.name == "level")
            .expect("level property");
        assert_eq!(level.datatype, Datatype::Integer);

        let state = ont
            .constraints
            .iter()
            .find(|c| c.property.as_deref() == Some("state"))
            .expect("state constraint");
        assert_eq!(state.kind, ConstraintKind::In);
        assert_eq!(state.target_class, "M");
        assert_eq!(
            state.value.as_ref().and_then(|v| v.as_array()),
            Some(&vec![serde_json::json!("NEW"), serde_json::json!("DONE")])
        );
        let level_constraint = ont
            .constraints
            .iter()
            .find(|c| c.property.as_deref() == Some("level"))
            .expect("level constraint");
        assert_eq!(
            level_constraint.value.as_ref().and_then(|v| v.as_array()),
            Some(&vec![serde_json::json!(1), serde_json::json!(2)])
        );
    }

    #[test]
    fn operations_are_skipped_and_never_become_classes() {
        let ttl = format!(
            "{HEADER}\
:In a samm:Entity ; samm:properties ( ) .
:InChar a samm-c:SingleEntity ; samm:dataType :In .
:input a samm:Property ; samm:characteristic :InChar .
:output a samm:Property ; samm:characteristic samm-c:Text .
:run a samm:Operation ; samm:input ( :input ) ; samm:output :output .
:M a samm:Aspect ; samm:properties ( ) ; samm:operations ( :run ) .
"
        );
        let ont = parse(&ttl).unwrap();
        ont.validate_structure().unwrap();
        let names: Vec<&str> = ont.classes.iter().map(|c| c.name.as_str()).collect();
        assert!(names.contains(&"M"), "{names:?}");
        assert!(names.contains(&"In"), "{names:?}");
        assert!(
            !names.contains(&"run"),
            "operation leaked as class: {names:?}"
        );
        assert!(
            !ont.relationships.iter().any(|r| r.name == "input"),
            "operation input leaked as relationship"
        );
        assert!(
            !ont.properties
                .iter()
                .any(|p| p.name == "input" || p.name == "output"),
            "operation-only properties leaked"
        );
    }

    #[test]
    fn undeclared_entity_names_property_and_entity() {
        let ttl = format!(
            "{HEADER}\
:GhostChar a samm-c:SingleEntity ; samm:dataType :Ghost .
:ghost a samm:Property ; samm:characteristic :GhostChar .
:M a samm:Aspect ; samm:properties ( :ghost ) .
"
        );
        let msg = err(&ttl);
        assert!(
            msg.contains("'ghost'") && msg.contains("'Ghost'"),
            "must name property and entity: {msg}"
        );
    }

    #[test]
    fn unsupported_characteristics_name_construct_and_property() {
        for (local, construct) in [
            ("Either", "samm-c:Either"),
            ("StructuredValue", "samm-c:StructuredValue"),
            ("Trait", "samm-c:Trait"),
            ("Duration", "samm-c:Duration"),
        ] {
            let ttl = format!(
                "{HEADER}\
:C a samm-c:{local} .
:p a samm:Property ; samm:characteristic :C .
:M a samm:Aspect ; samm:properties ( :p ) .
"
            );
            let msg = err(&ttl);
            assert!(
                msg.contains(construct) && msg.contains("'p'"),
                "{construct}: {msg}"
            );
        }
    }

    #[test]
    fn unknown_samm_c_characteristic_used_directly_fails() {
        let ttl = format!(
            "{HEADER}\
:p a samm:Property ; samm:characteristic samm-c:TimeSeries .
:M a samm:Aspect ; samm:properties ( :p ) .
"
        );
        let msg = err(&ttl);
        assert!(
            msg.contains("samm-c:TimeSeries") && msg.contains("'p'"),
            "{msg}"
        );
    }

    #[test]
    fn abstract_entity_extends_and_events_are_rejected() {
        let cases = [
            (
                format!("{HEADER}:X a samm:AbstractEntity ; samm:properties ( ) ."),
                "samm:AbstractEntity",
            ),
            (
                format!(
                    "{HEADER}\
:Base a samm:Entity ; samm:properties ( ) .
:Child a samm:Entity ; samm:extends :Base ; samm:properties ( ) .
"
                ),
                "samm:extends",
            ),
            (
                format!(
                    "{HEADER}\
:Ev a samm:Aspect ; samm:properties ( ) ; samm:events ( :sub ) .
:sub a samm:Aspect ; samm:properties ( ) .
"
                ),
                "samm:events",
            ),
        ];
        for (ttl, construct) in cases {
            let msg = err(&ttl);
            assert!(msg.contains(construct), "{construct}: {msg}");
        }
    }

    #[test]
    fn zero_classes_fail() {
        let ttl = format!(
            "{HEADER}\
:p a samm:Property ; samm:characteristic samm-c:Text .
"
        );
        let msg = err(&ttl);
        assert!(msg.contains("no samm:Aspect or samm:Entity"), "{msg}");
    }

    #[test]
    fn malformed_turtle_fails() {
        let msg = err("@prefix broken");
        assert!(msg.starts_with("parse error"), "{msg}");
    }

    #[test]
    fn declaration_faults_are_loud() {
        // Class lists an undeclared property.
        let ttl = format!("{HEADER}:M a samm:Aspect ; samm:properties ( :ghost ) .");
        assert!(err(&ttl).contains("not a declared samm:Property"));

        // Used property without a characteristic.
        let ttl = format!(
            "{HEADER}\
:p a samm:Property .
:M a samm:Aspect ; samm:properties ( :p ) .
"
        );
        assert!(err(&ttl).contains("'p' has no samm:characteristic"));

        // Characteristic that is never declared.
        let ttl = format!(
            "{HEADER}\
:p a samm:Property ; samm:characteristic :Missing .
:M a samm:Aspect ; samm:properties ( :p ) .
"
        );
        assert!(err(&ttl).contains("'Missing' which is not declared"));

        // Enumeration without an xsd/rdf dataType.
        let ttl = format!(
            "{HEADER}\
:E a samm-c:Enumeration ; samm-c:values ( \"A\" ) .
:p a samm:Property ; samm:characteristic :E .
:M a samm:Aspect ; samm:properties ( :p ) .
"
        );
        assert!(err(&ttl).contains("'E' (used by samm:Property 'p') has no samm:dataType"));

        // A single-valued predicate declared twice with different values.
        let ttl = format!(
            "{HEADER}\
:A a samm:Entity ; samm:properties ( ) .
:B a samm:Entity ; samm:properties ( ) .
:p a samm:Property ; samm:characteristic :C .
:C a samm:Characteristic ; samm:dataType :A, :B .
:M a samm:Aspect ; samm:properties ( :p ) .
"
        );
        assert!(err(&ttl).contains("'C' declares samm:dataType more than once"));
    }

    #[test]
    fn collection_of_scalars_stays_one_property() {
        let ttl = format!(
            "{HEADER}\
:Tags a samm-c:List ; samm:dataType xsd:string .
:tags a samm:Property ; samm:characteristic :Tags .
:M a samm:Aspect ; samm:properties ( :tags ) .
"
        );
        let ont = parse(&ttl).unwrap();
        ont.validate_structure().unwrap();
        assert!(ont.relationships.is_empty());
        let tags = &ont.properties[0];
        assert_eq!(tags.name, "tags");
        assert_eq!(tags.datatype, Datatype::String);
    }
}
