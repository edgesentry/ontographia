//! Parsed RDF graph: every triple of the source, deduplicated and indexed
//! by subject, with the literal and RDF-collection helpers built on it.

use indexmap::IndexMap;
use ontographia_core::error::{OntographiaError, Result};
use rio_api::model::{Literal, Subject, Term, Triple};
use rio_api::parser::TriplesParser;
use rio_turtle::{TurtleError, TurtleParser};

use super::{key_of_iri, local_name};

pub(super) const RDF_TYPE: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#type";
const RDF_FIRST: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#first";
const RDF_REST: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#rest";
const RDF_NIL: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#nil";
/// Datatype IRI of every language-tagged literal.
pub(super) const RDF_LANGSTRING: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#langString";

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Node {
    Iri(String),
    Blank(String),
    Literal { value: String, datatype: String },
}

impl Node {
    /// Stable key under which a subject is indexed.
    pub(super) fn key(&self) -> String {
        match self {
            Node::Iri(iri) => key_of_iri(iri),
            Node::Blank(id) => format!("_:{id}"),
            Node::Literal { .. } => String::new(),
        }
    }

    pub(super) fn iri(&self) -> Option<&str> {
        match self {
            Node::Iri(iri) => Some(iri),
            _ => None,
        }
    }

    /// Human-facing name used in error messages.
    pub(super) fn display(&self) -> &str {
        match self {
            Node::Iri(iri) => local_name(iri),
            Node::Blank(id) => id,
            Node::Literal { value, .. } => value,
        }
    }
}

pub(super) struct OwnedTriple {
    pub(super) subject: Node,
    pub(super) predicate: String,
    pub(super) object: Node,
}

/// All triples of the file, deduplicated (an RDF graph is a set of triples,
/// and Aspect Models may repeat a declaration verbatim) and indexed by
/// subject key.
#[derive(Default)]
pub(super) struct Graph {
    pub(super) triples: Vec<OwnedTriple>,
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
    pub(super) fn meta_single<'a>(
        &'a self,
        subject_key: &str,
        local: &str,
        owner: &str,
    ) -> Result<Option<&'a Node>> {
        self.single_object_matching(subject_key, &format!("samm:{local}"), owner, |p| {
            super::samm_meta_local(p) == Some(local)
        })
    }

    /// Single `samm-c:<local>` predicate object of a subject.
    pub(super) fn char_single<'a>(
        &'a self,
        subject_key: &str,
        local: &str,
        owner: &str,
    ) -> Result<Option<&'a Node>> {
        self.single_object_matching(subject_key, &format!("samm-c:{local}"), owner, |p| {
            super::samm_char_local(p) == Some(local)
        })
    }
}

pub(super) fn parse_graph(source: &[u8]) -> Result<Graph> {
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
        Literal::LanguageTaggedString { .. } => RDF_LANGSTRING,
        Literal::Typed { datatype, .. } => datatype.iri,
    }
}

fn malformed(owner: &str) -> OntographiaError {
    OntographiaError::Validation(format!("malformed RDF collection in {owner}"))
}

/// Items of the RDF collection starting at `head`; `()` (rdf:nil) is empty.
pub(super) fn collection_items<'a>(
    graph: &'a Graph,
    head: &Node,
    owner: &str,
) -> Result<Vec<&'a Node>> {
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
