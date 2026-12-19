//! Deterministic W3C PROV-O Turtle emission for one Ontographia query run.
//!
//! The emitter is pure: it performs Intent validation itself, never reads a
//! clock or randomness source, sorts every subject/predicate/object, and only
//! emits Cypher, execution, or answer records after validation succeeds.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use sha2::{Digest, Sha256};

use crate::ast::EmittedQuery;
use crate::builder::{build_ast, validate_intent};
use crate::com::CanonicalOntology;
use crate::emit::{emit_query, Dialect};
use crate::error::{OntographiaError, Result};
use crate::intent::{Intent, ReturnItem};

pub const PRIORA_BASE_IRI: &str = "https://edgesentry.io/priora/ontology/lineage";
pub const ONTOGRAPHIA_QUERY_BASE_IRI: &str = "https://edgesentry.io/ontographia/provenance/queries";
pub const ONTOGRAPHIA_TOOL_BASE_IRI: &str = "https://edgesentry.io/ontographia/tools/ontographia";

const PROV_ENTITY: &str = "prov:Entity";
const PROV_ACTIVITY: &str = "prov:Activity";
const PROV_SOFTWARE_AGENT: &str = "prov:SoftwareAgent";
const PROV_USED: &str = "prov:used";
const PROV_WAS_GENERATED_BY: &str = "prov:wasGeneratedBy";
const PROV_WAS_DERIVED_FROM: &str = "prov:wasDerivedFrom";
const PROV_WAS_ASSOCIATED_WITH: &str = "prov:wasAssociatedWith";
const PROV_GENERATED_AT_TIME: &str = "prov:generatedAtTime";
const DCTERMS_IDENTIFIER: &str = "dcterms:identifier";
const DCTERMS_IS_PART_OF: &str = "dcterms:isPartOf";
const RDFS_LABEL: &str = "rdfs:label";
const SC_SOFTWARE_VERSION: &str = "sc:softwareVersion";
const SC_VERSION: &str = "sc:version";
const XSD_DATE_TIME: &str = "xsd:dateTime";
const XSD_INTEGER: &str = "xsd:integer";

const OTG_CONTENT_HASH: &str = "otg:contentHash";
const OTG_CONTENT_JSON: &str = "otg:contentJson";
const OTG_VALIDATION_STATUS: &str = "otg:validationStatus";
const OTG_VIOLATION: &str = "otg:violation";
const OTG_CYPHER: &str = "otg:cypher";
const OTG_PARAMETERS_JSON: &str = "otg:parametersJson";
const OTG_ROW_COUNT: &str = "otg:rowCount";
const OTG_SNAPSHOT_ID: &str = "otg:snapshotId";
const OTG_ONTOLOGY_FORMAT: &str = "otg:ontologyFormat";
const OTG_ONTOLOGY_URI: &str = "otg:ontologyUri";
const PRIORA_UPSTREAM_COMMIT: &str = "priora:upstream_commit";
const PRIORA_CODEBASE_VERSION: &str = "priora:codebase_version";

/// Versioned node data referenced by a query execution.
///
/// `id` is the priora node id before percent-encoding. Optional fields are
/// copied only when the retrieved node data provides them.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ReferencedNode {
    pub id: String,
    pub retrieved_at: Option<String>,
    pub upstream_commit: Option<String>,
    pub codebase_version: Option<String>,
}

impl ReferencedNode {
    pub fn new(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            retrieved_at: None,
            upstream_commit: None,
            codebase_version: None,
        }
    }
}

/// Turtle plus the machine-readable facts needed by callers and tests.
#[derive(Debug, Clone)]
pub struct QueryProvenance {
    pub turtle: String,
    pub run_id: String,
    pub intent_hash: String,
    pub ontology_hash: String,
    pub validation_passed: bool,
    pub validation_violation: Option<String>,
    /// Present only when validation passed. It is absent for a failed Intent,
    /// which is also the signal that no query may be executed.
    pub emitted_query: Option<EmittedQuery>,
}

/// Percent-encode exactly as priora does: ASCII alphanumeric plus `-`, `_`,
/// `.`, `~` are unescaped; every other UTF-8 byte becomes uppercase `%XX`.
pub fn percent_encode(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for byte in raw.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(char::from(byte));
        } else {
            write!(out, "%{byte:02X}").expect("writing to String cannot fail");
        }
    }
    out
}

pub fn priora_snapshot_iri(snapshot_id: &str) -> String {
    format!(
        "{PRIORA_BASE_IRI}/snapshots/{}",
        percent_encode(snapshot_id)
    )
}

pub fn priora_node_iri(snapshot_id: &str, node_id: &str) -> String {
    format!(
        "{}/nodes/{}",
        priora_snapshot_iri(snapshot_id),
        percent_encode(node_id)
    )
}

pub fn ontographia_tool_iri() -> String {
    format!("{ONTOGRAPHIA_TOOL_BASE_IRI}/{}", env!("CARGO_PKG_VERSION"))
}

/// Build the companion Intent used to collect versioned node metadata for
/// every node alias bound by the main pattern of `intent`.
///
/// The pattern, filters, negated sub-patterns, and optionality are preserved;
/// only the projection changes. Properties are projected only when the class
/// ontology declares them. Aliases are sorted so the resulting Intent is
/// deterministic. Result column names use `alias__property`.
pub fn referenced_node_metadata_intent(ontology: &CanonicalOntology, intent: &Intent) -> Intent {
    let mut aliases = BTreeMap::new();
    aliases.insert(intent.start.alias.clone(), intent.start.class.clone());
    for step in &intent.traverse {
        aliases.insert(step.to.alias.clone(), step.to.class.clone());
    }

    let mut returns = Vec::new();
    for (alias, class) in aliases {
        for property in ["id", "retrieved_at", "upstream_commit", "codebase_version"] {
            if ontology.resolve_property(&class, property).is_some() {
                returns.push(ReturnItem {
                    alias: alias.clone(),
                    property: Some(property.to_owned()),
                    aggregate: None,
                    as_name: Some(format!("{alias}__{property}")),
                });
            }
        }
    }

    Intent {
        start: intent.start.clone(),
        traverse: intent.traverse.clone(),
        filter: intent.filter.clone(),
        not_exists: intent.not_exists.clone(),
        r#return: returns,
        order_by: None,
        limit: None,
        skip: None,
        optional: intent.optional,
        distinct: true,
    }
}

/// Inputs for deterministic PROV-O emission of one query run.
#[derive(Debug, Clone, Copy)]
pub struct QueryProvenanceInput<'a> {
    pub ontology: &'a CanonicalOntology,
    pub intent: &'a Intent,
    pub dialect: Dialect,
    pub snapshot_id: &'a str,
    pub referenced_nodes: &'a [ReferencedNode],
    pub answer_rows: &'a [serde_json::Value],
    pub run_id: Option<&'a str>,
    pub generated_at: Option<&'a str>,
}

/// Validate `input.intent` and emit deterministic PROV-O Turtle for one query run.
///
/// Validation is deliberately repeated inside this function. Consequently a
/// failing Intent produces only Intent/ontology/validation/tool records: no
/// Cypher text, no query entity, no execution activity, and no answer entity.
/// `referenced_nodes` and `answer_rows` are ignored in that failure case.
pub fn emit_query_provenance(input: QueryProvenanceInput<'_>) -> Result<QueryProvenance> {
    let QueryProvenanceInput {
        ontology,
        intent,
        dialect,
        snapshot_id,
        referenced_nodes,
        answer_rows,
        run_id,
        generated_at,
    } = input;
    let intent_json = canonical_json(intent)?;
    let intent_hash = sha256_hex(intent_json.as_bytes());
    let ontology_json = canonical_json(ontology)?;
    let ontology_hash = sha256_hex(ontology_json.as_bytes());
    let run_id = run_id.map(str::to_owned).unwrap_or_else(|| {
        let material = canonical_json(&serde_json::json!([
            &intent_hash,
            &ontology_hash,
            snapshot_id
        ]))
        .expect("a JSON array of strings is always serializable");
        format!("sha256-{}", sha256_hex(material.as_bytes()))
    });

    let base = format!("{ONTOGRAPHIA_QUERY_BASE_IRI}/{}", percent_encode(&run_id));
    let intent_iri = format!("{base}#intent");
    let validation_iri = format!("{base}#validation");
    let validation_activity_iri = format!("{base}#validation-activity");
    let query_iri = format!("{base}#query");
    let execution_iri = format!("{base}#execution");
    let answer_iri = format!("{base}#answer");
    let tool_iri = ontographia_tool_iri();
    let snapshot_iri = priora_snapshot_iri(snapshot_id);
    let ontology_iri = ontology
        .source
        .uri
        .clone()
        .unwrap_or_else(|| format!("{base}#ontology"));

    let validated = validate_intent(ontology, intent.clone());
    let validation_passed = validated.is_ok();
    let validation_violation = validated.as_ref().err().map(violation_message);

    let mut graph = TurtleGraph::default();
    add_tool(&mut graph, &tool_iri);

    graph.add_type(&intent_iri, PROV_ENTITY);
    graph.add_literal(
        &intent_iri,
        DCTERMS_IDENTIFIER,
        &format!("sha256:{intent_hash}"),
    );
    graph.add_literal(&intent_iri, OTG_CONTENT_HASH, &intent_hash);
    graph.add_literal(&intent_iri, OTG_CONTENT_JSON, &intent_json);
    add_generated_at(&mut graph, &intent_iri, generated_at);

    graph.add_type(&ontology_iri, PROV_ENTITY);
    graph.add_literal(&ontology_iri, OTG_CONTENT_HASH, &ontology_hash);
    if let Some(format) = &ontology.source.format {
        graph.add_literal(&ontology_iri, OTG_ONTOLOGY_FORMAT, format);
    }
    if let Some(uri) = &ontology.source.uri {
        graph.add_literal(&ontology_iri, DCTERMS_IDENTIFIER, uri);
        graph.add_literal(&ontology_iri, OTG_ONTOLOGY_URI, uri);
    }
    if let Some(version) = &ontology.source.version {
        graph.add_literal(&ontology_iri, SC_VERSION, version);
    }

    graph.add_type(&validation_activity_iri, PROV_ACTIVITY);
    graph.add_iri(&validation_activity_iri, PROV_USED, &intent_iri);
    graph.add_iri(&validation_activity_iri, PROV_USED, &ontology_iri);
    graph.add_iri(
        &validation_activity_iri,
        PROV_WAS_ASSOCIATED_WITH,
        &tool_iri,
    );

    graph.add_type(&validation_iri, PROV_ENTITY);
    graph.add_iri(
        &validation_iri,
        PROV_WAS_GENERATED_BY,
        &validation_activity_iri,
    );
    graph.add_literal(
        &validation_iri,
        OTG_VALIDATION_STATUS,
        if validation_passed { "pass" } else { "fail" },
    );
    if let Some(violation) = &validation_violation {
        graph.add_literal(&validation_iri, OTG_VIOLATION, violation);
    }
    add_generated_at(&mut graph, &validation_iri, generated_at);

    graph.add_type(&snapshot_iri, PROV_ENTITY);
    graph.add_literal(&snapshot_iri, DCTERMS_IDENTIFIER, snapshot_id);

    let mut emitted_query = None;
    if validation_passed {
        let validated = validated.expect("checked by validation_passed");
        let ast = build_ast(ontology, &validated)?;
        let emitted = emit_query(dialect, &ast, validated.params())?;

        let nodes = canonical_nodes(referenced_nodes);
        let node_iris: Vec<String> = nodes
            .iter()
            .map(|node| priora_node_iri(snapshot_id, &node.id))
            .collect();
        for (node, node_iri) in nodes.iter().zip(&node_iris) {
            add_referenced_node(&mut graph, node_iri, node, snapshot_id);
        }

        graph.add_type(&query_iri, PROV_ENTITY);
        graph.add_iri(&query_iri, PROV_WAS_DERIVED_FROM, &validation_iri);
        graph.add_literal(&query_iri, OTG_CYPHER, &emitted.query);
        let params_json = canonical_json(&emitted.params)?;
        graph.add_literal(&query_iri, OTG_PARAMETERS_JSON, &params_json);
        add_generated_at(&mut graph, &query_iri, generated_at);

        graph.add_type(&execution_iri, PROV_ACTIVITY);
        graph.add_iri(&execution_iri, PROV_USED, &query_iri);
        graph.add_iri(&execution_iri, PROV_USED, &snapshot_iri);
        for node_iri in &node_iris {
            graph.add_iri(&execution_iri, PROV_USED, node_iri);
        }
        graph.add_iri(&execution_iri, PROV_WAS_ASSOCIATED_WITH, &tool_iri);

        let answer_json = canonical_json(&answer_rows)?;
        let answer_hash = sha256_hex(answer_json.as_bytes());
        graph.add_type(&answer_iri, PROV_ENTITY);
        graph.add_iri(&answer_iri, PROV_WAS_GENERATED_BY, &execution_iri);
        graph.add_iri(&answer_iri, PROV_WAS_DERIVED_FROM, &query_iri);
        for node_iri in &node_iris {
            graph.add_iri(&answer_iri, PROV_WAS_DERIVED_FROM, node_iri);
        }
        graph.add_literal(
            &answer_iri,
            DCTERMS_IDENTIFIER,
            &format!("sha256:{answer_hash}"),
        );
        graph.add_literal(&answer_iri, OTG_CONTENT_HASH, &answer_hash);
        graph.add_typed_literal(
            &answer_iri,
            OTG_ROW_COUNT,
            &answer_rows.len().to_string(),
            XSD_INTEGER,
        );
        add_generated_at(&mut graph, &answer_iri, generated_at);

        emitted_query = Some(emitted);
    }

    Ok(QueryProvenance {
        turtle: graph.render(),
        run_id,
        intent_hash,
        ontology_hash,
        validation_passed,
        validation_violation,
        emitted_query,
    })
}

fn violation_message(error: &OntographiaError) -> String {
    match error {
        OntographiaError::Validation(message) => message.clone(),
        other => other.to_string(),
    }
}

fn add_tool(graph: &mut TurtleGraph, tool_iri: &str) {
    graph.add_type(tool_iri, PROV_SOFTWARE_AGENT);
    graph.add_literal(tool_iri, DCTERMS_IDENTIFIER, "ontographia");
    graph.add_literal(
        tool_iri,
        RDFS_LABEL,
        &format!("ontographia {}", env!("CARGO_PKG_VERSION")),
    );
    graph.add_literal(tool_iri, SC_SOFTWARE_VERSION, env!("CARGO_PKG_VERSION"));
}

fn add_generated_at(graph: &mut TurtleGraph, subject: &str, generated_at: Option<&str>) {
    if let Some(value) = generated_at {
        graph.add_typed_literal(subject, PROV_GENERATED_AT_TIME, value, XSD_DATE_TIME);
    }
}

fn add_referenced_node(
    graph: &mut TurtleGraph,
    node_iri: &str,
    node: &ReferencedNode,
    snapshot_id: &str,
) {
    graph.add_type(node_iri, PROV_ENTITY);
    graph.add_literal(node_iri, DCTERMS_IDENTIFIER, &node.id);
    graph.add_literal(node_iri, OTG_SNAPSHOT_ID, snapshot_id);
    graph.add_iri(
        node_iri,
        DCTERMS_IS_PART_OF,
        &priora_snapshot_iri(snapshot_id),
    );
    if let Some(retrieved_at) = &node.retrieved_at {
        graph.add_typed_literal(
            node_iri,
            PROV_GENERATED_AT_TIME,
            retrieved_at,
            XSD_DATE_TIME,
        );
    }
    if let Some(upstream_commit) = &node.upstream_commit {
        graph.add_literal(node_iri, PRIORA_UPSTREAM_COMMIT, upstream_commit);
    }
    if let Some(codebase_version) = &node.codebase_version {
        graph.add_literal(node_iri, PRIORA_CODEBASE_VERSION, codebase_version);
    }
}

fn canonical_nodes(nodes: &[ReferencedNode]) -> Vec<ReferencedNode> {
    let mut by_id: BTreeMap<String, ReferencedNode> = BTreeMap::new();
    for node in nodes {
        by_id
            .entry(node.id.clone())
            .and_modify(|existing| {
                merge_option(&mut existing.retrieved_at, &node.retrieved_at);
                merge_option(&mut existing.upstream_commit, &node.upstream_commit);
                merge_option(&mut existing.codebase_version, &node.codebase_version);
            })
            .or_insert_with(|| node.clone());
    }
    by_id.into_values().collect()
}

fn merge_option(target: &mut Option<String>, incoming: &Option<String>) {
    match (&*target, incoming) {
        (Some(current), Some(new)) if new < current => *target = Some(new.clone()),
        (None, Some(new)) => *target = Some(new.clone()),
        _ => {}
    }
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for byte in digest {
        write!(out, "{byte:02x}").expect("writing to String cannot fail");
    }
    out
}

fn canonical_json<T: serde::Serialize>(value: &T) -> Result<String> {
    let value = serde_json::to_value(value)?;
    Ok(canonical_json_value(&value))
}

fn canonical_json_value(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::Null => "null".to_owned(),
        serde_json::Value::Bool(b) => b.to_string(),
        serde_json::Value::Number(n) => n.to_string(),
        serde_json::Value::String(_) => {
            serde_json::to_string(value).expect("serializing a string cannot fail")
        }
        serde_json::Value::Array(items) => {
            let inner: Vec<String> = items.iter().map(canonical_json_value).collect();
            format!("[{}]", inner.join(","))
        }
        serde_json::Value::Object(map) => {
            let mut keys: Vec<&str> = map.keys().map(String::as_str).collect();
            keys.sort_unstable();
            let inner: Vec<String> = keys
                .into_iter()
                .map(|key| {
                    let key_json =
                        serde_json::to_string(key).expect("serializing a string cannot fail");
                    format!("{}:{}", key_json, canonical_json_value(&map[key]))
                })
                .collect();
            format!("{{{}}}", inner.join(","))
        }
    }
}

fn escape_turtle_literal(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 || c == '\u{7f}' => {
                write!(out, "\\u{:04X}", c as u32).expect("writing to String cannot fail");
            }
            other => out.push(other),
        }
    }
    out
}

#[derive(Default)]
struct TurtleGraph {
    triples: BTreeMap<String, BTreeMap<&'static str, BTreeSet<String>>>,
}

impl TurtleGraph {
    fn add_type(&mut self, subject: &str, rdf_type: &'static str) {
        self.add_object(subject, "a", rdf_type.to_owned());
    }

    fn add_iri(&mut self, subject: &str, predicate: &'static str, object_iri: &str) {
        self.add_object(subject, predicate, format!("<{object_iri}>"));
    }

    fn add_literal(&mut self, subject: &str, predicate: &'static str, value: &str) {
        self.add_object(
            subject,
            predicate,
            format!("\"{}\"", escape_turtle_literal(value)),
        );
    }

    fn add_typed_literal(
        &mut self,
        subject: &str,
        predicate: &'static str,
        value: &str,
        datatype: &'static str,
    ) {
        self.add_object(
            subject,
            predicate,
            format!("\"{}\"^^{datatype}", escape_turtle_literal(value)),
        );
    }

    fn add_object(&mut self, subject: &str, predicate: &'static str, object: String) {
        self.triples
            .entry(subject.to_owned())
            .or_default()
            .entry(predicate)
            .or_default()
            .insert(object);
    }

    fn render(&self) -> String {
        let mut out = String::new();
        out.push_str("@prefix prov: <http://www.w3.org/ns/prov#> .\n");
        out.push_str("@prefix priora: <https://edgesentry.io/priora/ontology/lineage#> .\n");
        out.push_str("@prefix dcterms: <http://purl.org/dc/terms/> .\n");
        out.push_str("@prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> .\n");
        out.push_str("@prefix sc: <https://schema.org/> .\n");
        out.push_str("@prefix xsd: <http://www.w3.org/2001/XMLSchema#> .\n");
        out.push_str("@prefix otg: <https://edgesentry.io/ontographia/ontology/provenance#> .\n\n");

        for (subject, predicates) in &self.triples {
            write!(out, "<{subject}>").expect("writing to String cannot fail");
            for (index, (predicate, objects)) in predicates.iter().enumerate() {
                if index == 0 {
                    write!(out, " {predicate} ").expect("writing to String cannot fail");
                } else {
                    write!(out, " ;\n    {predicate} ").expect("writing to String cannot fail");
                }
                for (object_index, object) in objects.iter().enumerate() {
                    if object_index > 0 {
                        out.push_str(",\n        ");
                    }
                    out.push_str(object);
                }
            }
            out.push_str(" .\n\n");
        }
        out
    }
}

#[cfg(test)]
mod tests;
