//! SAMM (Semantic Aspect Meta Model) Aspect Model adapter (issue #200).
//!
//! SAMM Aspect Models are Turtle documents built from the SAMM vocabularies
//! (`urn:samm:org.eclipse.esmf.samm:meta-model:<version>#`,
//! `urn:samm:org.eclipse.esmf.samm:characteristic:<version>#`) instead of
//! `owl:Class`, `sh:NodeShape` or `skos:Concept`. Detection is content
//! based: a file belongs to this adapter only when a triple actually uses
//! the meta-model namespace — as a SAMM predicate or as an `rdf:type`
//! object (a real aspect model always has `a samm:Aspect` or
//! `a samm:Entity`). The namespace in a comment, a string literal or an
//! unused `@prefix` declaration never claims a file, and neither does a
//! `.ttl` path hint alone; OWL/SHACL/SKOS Turtle keeps its own adapter. The
//! registry probes this adapter before the Turtle/OWL one. Only standard
//! SAMM terms are interpreted — no vocabulary of a specific model,
//! industry or data space.
//!
//! # Supported subset
//!
//! | SAMM construct | COM mapping |
//! |---|---|
//! | `samm:Aspect`, `samm:Entity` | class named after the IRI local name, in declaration order |
//! | `samm:properties` collection of an Aspect/Entity | class members; an item is a `samm:Property` IRI or a blank node `[ samm:property … ; samm:optional true ]` |
//! | `samm:Property` with a scalar characteristic | property of the owning class |
//! | characteristic resolving to a declared class (`samm-c:SingleEntity`, a collection characteristic, or any characteristic whose `samm:dataType` is a declared `samm:Aspect`/`samm:Entity`) | relationship from the owning class to that class |
//! | `samm-c:Enumeration` / `samm-c:State` `samm-c:values` | property plus an allowed-values [`ontographia_core::com::ConstraintKind::In`] constraint (COM has no dedicated enum field, so none is invented) |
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
//!   classes, but COM allows one relationship per name. Names are allocated
//!   deterministically across the full set of entity-valued properties:
//!   single-use properties are reserved first and keep their plain local
//!   name; every shared-property use then takes
//!   `{property}_{source class}` (e.g. `priceInfos_Invoice`), and while that
//!   candidate is already taken — by a reserved single-use name or an
//!   earlier shared use — a numeric suffix `_2`, `_3`, … is appended in
//!   declaration order. Every (source class, property) pair keeps its own
//!   edge and the name stays derivable without reading the file. Generated
//!   names are never merged silently: the registry-wide `validate_structure`
//!   reports duplicates.
//! - **Ignored (non-structural):** `samm:preferredName`, `samm:description`,
//!   `samm:exampleValue`, `samm:see`, `samm:unit`, `samm:payloadName`,
//!   `samm:notInPayload`.
//!
//! # Failures (never a silent partial load)
//!
//! - malformed Turtle, or 0 classes (no `samm:Aspect`/`samm:Entity`);
//! - every declared `samm:Property` and every declared characteristic is
//!   validated before COM assembly — including the ones used only by
//!   operations or not used at all: a declared property must have a
//!   `samm:characteristic` that resolves, and a declared characteristic
//!   must resolve on its own (undeclared entity target, unsupported
//!   `samm-c` kind, missing `samm:dataType`, …), with the same errors as
//!   the reachable ones;
//! - `samm-c:defaultValue` on any characteristic (COM has no default-value
//!   field) — the error names the characteristic;
//! - a language-tagged (`rdf:langString`) value in `samm-c:values` (COM
//!   cannot hold language tags, so equal lexical values with different
//!   tags would look like duplicates) — the error names the characteristic;
//! - a declaration carrying several `a` types is merged deterministically: a
//!   specific characteristic kind beats the generic `samm:Characteristic`,
//!   and two different specific kinds are rejected as ambiguous;
//! - a property referencing an entity that is not declared — the error names
//!   the property and the entity;
//! - `samm:AbstractEntity`, `samm:extends`, a non-empty `samm:events`
//!   collection, `samm-c:Either`, `samm-c:StructuredValue`, `samm-c:Trait`
//!   and any other characteristic outside the subset above — the error names
//!   the construct and the affected subject;
//! - a class listing an undeclared property, a used property without
//!   `samm:characteristic`, an undeclared characteristic, or a single-valued
//!   SAMM predicate declared more than once.

mod build;
mod graph;
mod model;
mod resolve;

#[cfg(test)]
mod tests;

use ontographia_core::com::CanonicalOntology;
use ontographia_core::error::{OntographiaError, Result};
use rio_api::model::{Term, Triple};
use rio_api::parser::TriplesParser;
use rio_turtle::{TurtleError, TurtleParser};

use crate::registry::OntologyAdapter;

const SAMM_META_NS: &str = "urn:samm:org.eclipse.esmf.samm:meta-model:";
const SAMM_CHAR_NS: &str = "urn:samm:org.eclipse.esmf.samm:characteristic:";

/// Local name of a SAMM IRI: everything after the last `#`. SAMM namespaces
/// are URNs ending in `#`, so this is version-agnostic.
pub(super) fn local_name(iri: &str) -> &str {
    iri.rsplit_once('#').map(|(_, local)| local).unwrap_or(iri)
}

/// Local name of a meta-model term, or `None` outside the namespace
/// (`Some("Aspect")` for `urn:samm:org.eclipse.esmf.samm:meta-model:2.1.0#Aspect`).
pub(super) fn samm_meta_local(iri: &str) -> Option<&str> {
    iri.strip_prefix(SAMM_META_NS).map(local_name)
}

/// Local name of a characteristic-namespace term, version-agnostic.
pub(super) fn samm_char_local(iri: &str) -> Option<&str> {
    iri.strip_prefix(SAMM_CHAR_NS).map(local_name)
}

/// Subject key of a named IRI.
pub(super) fn key_of_iri(iri: &str) -> String {
    format!("<{iri}>")
}

/// A SAMM construct outside the supported subset, naming the affected
/// subject.
pub(super) fn unsupported(subject: &str, construct: &str) -> OntographiaError {
    OntographiaError::Validation(format!(
        "unsupported SAMM construct '{construct}' on '{subject}'"
    ))
}

pub struct SammAdapter;

impl OntologyAdapter for SammAdapter {
    fn name(&self) -> &'static str {
        "samm"
    }

    /// Content based: a triple must actually use the meta-model namespace —
    /// as a SAMM predicate or as an `rdf:type` object (a SAMM model always
    /// has one, `a samm:Aspect` or `a samm:Entity` at minimum). The
    /// namespace in a comment, a string literal or an unused `@prefix`
    /// declaration never claims a file, and neither does a `.ttl` path
    /// hint alone. A file that does not parse as Turtle is declined, not
    /// claimed.
    fn detect(source: &[u8], _path_hint: Option<&str>) -> bool {
        // Cheap pre-filter before the RDF parse runs.
        if !String::from_utf8_lossy(source).contains(SAMM_META_NS) {
            return false;
        }
        let mut used = false;
        let mut on_triple = |triple: Triple<'_>| -> std::result::Result<(), TurtleError> {
            if samm_meta_local(triple.predicate.iri).is_some()
                || (triple.predicate.iri == graph::RDF_TYPE
                    && matches!(triple.object, Term::NamedNode(n) if samm_meta_local(n.iri).is_some()))
            {
                used = true;
            }
            Ok(())
        };
        TurtleParser::new(source, None)
            .parse_all(&mut on_triple)
            .is_ok()
            && used
    }

    fn parse(source: &[u8]) -> Result<CanonicalOntology> {
        let graph = graph::parse_graph(source)?;
        let model = model::classify(&graph)?;
        build::build_ontology(&graph, &model)
    }

    fn supported_extensions() -> &'static [&'static str] {
        &[".ttl"]
    }
}
