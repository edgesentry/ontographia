//! PROV-O integration coverage for issue #231. The committed priora export was
//! generated from priora 923e2de96a199e51dfc1fa62d9ae955abcd30fbea18f69deaf724c91a62c4666
//! with priora's bundle-row validation bypassed because this pinned snapshot
//! predates priora's edge `retrieved_at` requirement.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::OnceLock;

use ontographia_adapters::load_ontology_from_path;
use ontographia_core::ast::EmittedQuery;
use ontographia_core::com::CanonicalOntology;
use ontographia_core::emit::Dialect;
use ontographia_core::intent::Intent;
use ontographia_core::prov::{
    emit_query_provenance, ontographia_tool_iri, percent_encode, priora_node_iri,
    priora_snapshot_iri, referenced_node_metadata_intent, QueryProvenance, QueryProvenanceInput,
    ReferencedNode, ONTOGRAPHIA_QUERY_BASE_IRI,
};
use ontographia_core::{Engine, OntographiaError};
use ontographia_integration_tests::{execute_readonly, load_priora_snapshot};
use rio_api::model::{Literal, Subject, Term};
use rio_api::parser::TriplesParser;
use rio_turtle::{TurtleError, TurtleParser};
use sha2::{Digest, Sha256};

#[path = "provenance/upstream.rs"]
mod upstream;

const SNAPSHOT_ID: &str = "so101-20261213-49125718560-1";
const RUN_ID: &str = "issue-231-v30-datasets";
const MJCF_RUN_ID: &str = "issue-231-so101-mjcf";
const GENERATED_AT: &str = "2026-12-13T15:08:00Z";
const ROBOTSTUDIO_ASSET_ID: &str = "robotstudio_so101";
const ROBOTSTUDIO_UPSTREAM_COMMIT: &str = "aec17bbc256d1a7342d53aaa4950595d4c30b40d";
const GOLDEN_TURTLE: &str = include_str!("fixtures/ontographia-prov-lm07-v30-datasets.ttl");
const PRIORA_TURTLE: &[u8] =
    include_bytes!("fixtures/priora-prov-so101-20261213-49125718560-1.ttl");
const RDF_TYPE: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#type";
const PROV_NS: &str = "http://www.w3.org/ns/prov#";
const PRIORA_NS: &str = "https://edgesentry.io/priora/ontology/lineage#";
const OTG_NS: &str = "https://edgesentry.io/ontographia/ontology/provenance#";
const DCTERMS_IDENTIFIER: &str = "http://purl.org/dc/terms/identifier";
const DCTERMS_IS_PART_OF: &str = "http://purl.org/dc/terms/isPartOf";
const XSD_DATE_TIME: &str = "http://www.w3.org/2001/XMLSchema#dateTime";
const XSD_INTEGER: &str = "http://www.w3.org/2001/XMLSchema#integer";

fn prov(local: &str) -> String {
    format!("{PROV_NS}{local}")
}

fn priora(local: &str) -> String {
    format!("{PRIORA_NS}{local}")
}

fn otg(local: &str) -> String {
    format!("{OTG_NS}{local}")
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum RdfObject {
    Iri(String),
    Blank(String),
    Literal {
        value: String,
        datatype: Option<String>,
    },
}

#[derive(Debug)]
struct OwnedTriple {
    subject: String,
    predicate: String,
    object: RdfObject,
}

fn parse_turtle(source: &[u8]) -> Vec<OwnedTriple> {
    let mut parser = TurtleParser::new(source, None);
    let mut triples = Vec::new();
    let mut on_triple = |triple: rio_api::model::Triple<'_>| -> Result<(), TurtleError> {
        triples.push(OwnedTriple {
            subject: subject_key(triple.subject),
            predicate: triple.predicate.iri.to_owned(),
            object: object_value(triple.object),
        });
        Ok(())
    };
    parser
        .parse_all(&mut on_triple)
        .expect("test Turtle must parse");
    triples
}

fn subject_key(subject: Subject<'_>) -> String {
    match subject {
        Subject::NamedNode(node) => node.iri.to_owned(),
        Subject::BlankNode(node) => format!("_:{}", node.id),
        Subject::Triple(_) => "_:reified".to_owned(),
    }
}

fn object_value(term: Term<'_>) -> RdfObject {
    match term {
        Term::NamedNode(node) => RdfObject::Iri(node.iri.to_owned()),
        Term::BlankNode(node) => RdfObject::Blank(node.id.to_owned()),
        Term::Literal(literal) => {
            let (value, datatype) = literal_parts(literal);
            RdfObject::Literal { value, datatype }
        }
        Term::Triple(_) => RdfObject::Blank("reified".to_owned()),
    }
}

fn literal_parts(literal: Literal<'_>) -> (String, Option<String>) {
    match literal {
        Literal::Simple { value } => (value.to_owned(), None),
        Literal::LanguageTaggedString { value, .. } => (value.to_owned(), None),
        Literal::Typed { value, datatype } => (value.to_owned(), Some(datatype.iri.to_owned())),
    }
}

fn objects(graph: &[OwnedTriple], subject: &str, predicate: &str) -> Vec<RdfObject> {
    graph
        .iter()
        .filter(|t| t.subject == subject && t.predicate == predicate)
        .map(|t| t.object.clone())
        .collect()
}

fn has_triple(graph: &[OwnedTriple], subject: &str, predicate: &str, object: &RdfObject) -> bool {
    graph
        .iter()
        .any(|t| t.subject == subject && t.predicate == predicate && &t.object == object)
}

fn typed_literal_object(value: &str, datatype: &str) -> RdfObject {
    RdfObject::Literal {
        value: value.to_owned(),
        datatype: Some(datatype.to_owned()),
    }
}

fn one_literal(graph: &[OwnedTriple], subject: &str, predicate: &str) -> String {
    let values = objects(graph, subject, predicate);
    assert_eq!(values.len(), 1, "expected one {predicate} on {subject}");
    match &values[0] {
        RdfObject::Literal { value, .. } => value.clone(),
        other => panic!("expected literal {predicate} on {subject}, got {other:?}"),
    }
}

fn subjects_of_type(graph: &[OwnedTriple], type_iri: &str) -> BTreeSet<String> {
    graph
        .iter()
        .filter(|t| t.predicate == RDF_TYPE && t.object == RdfObject::Iri(type_iri.to_owned()))
        .map(|t| t.subject.clone())
        .collect()
}

struct ValidRun {
    ontology: CanonicalOntology,
    intent: Intent,
    emitted: EmittedQuery,
    answer_rows: Vec<serde_json::Value>,
    metadata_rows: Vec<serde_json::Value>,
    referenced_nodes: Vec<ReferencedNode>,
    provenance: QueryProvenance,
}

fn valid_run() -> &'static ValidRun {
    static RUN: OnceLock<ValidRun> = OnceLock::new();
    RUN.get_or_init(load_valid_run)
}

fn load_valid_run() -> ValidRun {
    let run = load_run(
        include_str!("fixtures/prov-lm07-v30-datasets.intent.json"),
        RUN_ID,
    );
    assert_eq!(run.answer_rows.len(), 4, "pinned v3.0 answer drifted");
    assert!(
        run.referenced_nodes
            .iter()
            .any(|node| node.codebase_version.as_deref() == Some("v3.0")),
        "fixture must exercise codebase_version: {:?}",
        run.referenced_nodes
    );
    run
}

fn mjcf_run() -> &'static ValidRun {
    static RUN: OnceLock<ValidRun> = OnceLock::new();
    RUN.get_or_init(|| {
        load_run(
            include_str!("fixtures/prov-so101-mjcf-sim-assets.intent.json"),
            MJCF_RUN_ID,
        )
    })
}

fn load_run(intent_json: &str, run_id: &str) -> ValidRun {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let ontology =
        load_ontology_from_path(root.join("examples/llm/eval/fixtures/priora/lineage.linkml.yaml"))
            .expect("load priora LinkML ontology");
    let intent: Intent = serde_json::from_str(intent_json).expect("parse committed Intent fixture");
    let engine = Engine::new(ontology.clone());
    let emitted = engine
        .build(intent.clone(), Dialect::Cypher25)
        .expect("fixture Intent validates");
    let params_json = serde_json::to_value(&emitted.params).expect("params serialize");

    let mut conn = load_priora_snapshot(
        &root
            .join("examples/llm/eval/fixtures/priora/snapshot")
            .join(SNAPSHOT_ID),
    )
    .expect("load pinned priora snapshot");
    let answer_payload = execute_readonly(&mut conn, &emitted.query, &params_json);
    assert_eq!(
        answer_payload["ok"], true,
        "answer query failed: {answer_payload}"
    );
    let answer_rows = answer_payload["rows"]
        .as_array()
        .expect("answer rows array")
        .clone();
    assert!(!answer_rows.is_empty(), "fixture answer must be non-empty");

    let metadata_intent = referenced_node_metadata_intent(&ontology, &intent);
    let metadata_emitted = engine
        .build(metadata_intent, Dialect::Cypher25)
        .expect("metadata companion Intent validates");
    let metadata_params =
        serde_json::to_value(&metadata_emitted.params).expect("metadata params serialize");
    let metadata_payload = execute_readonly(&mut conn, &metadata_emitted.query, &metadata_params);
    assert_eq!(
        metadata_payload["ok"], true,
        "metadata query failed: {metadata_payload}"
    );
    let metadata_rows = metadata_payload["rows"]
        .as_array()
        .expect("metadata rows array")
        .clone();
    let referenced_nodes = collect_referenced_nodes(&metadata_rows);
    assert!(!referenced_nodes.is_empty());

    let provenance =
        emit_valid_provenance(&ontology, &intent, &referenced_nodes, &answer_rows, run_id);

    ValidRun {
        ontology,
        intent,
        emitted,
        answer_rows,
        metadata_rows,
        referenced_nodes,
        provenance,
    }
}

fn emit_valid_provenance(
    ontology: &CanonicalOntology,
    intent: &Intent,
    referenced_nodes: &[ReferencedNode],
    answer_rows: &[serde_json::Value],
    run_id: &str,
) -> QueryProvenance {
    let provenance = emit_query_provenance(QueryProvenanceInput {
        ontology,
        intent,
        dialect: Dialect::Cypher25,
        snapshot_id: SNAPSHOT_ID,
        referenced_nodes,
        answer_rows,
        run_id: Some(run_id),
        generated_at: Some(GENERATED_AT),
    })
    .expect("valid provenance emission");
    assert!(provenance.validation_passed);
    provenance
}

fn collect_referenced_nodes(rows: &[serde_json::Value]) -> Vec<ReferencedNode> {
    let mut nodes: BTreeMap<String, ReferencedNode> = BTreeMap::new();
    for row in rows {
        let object = row.as_object().expect("metadata row object");
        for (key, value) in object {
            let Some(alias) = key.strip_suffix("__id") else {
                continue;
            };
            let id = value.as_str().expect("node id string").to_owned();
            let entry = nodes
                .entry(id.clone())
                .or_insert_with(|| ReferencedNode::new(id));
            for property in ["retrieved_at", "upstream_commit", "codebase_version"] {
                let column = format!("{alias}__{property}");
                let value = object
                    .get(&column)
                    .and_then(|value| value.as_str())
                    .map(str::to_owned);
                merge_node_field(entry, property, value);
            }
        }
    }
    nodes.into_values().collect()
}

fn merge_node_field(node: &mut ReferencedNode, property: &str, value: Option<String>) {
    let target = match property {
        "retrieved_at" => &mut node.retrieved_at,
        "upstream_commit" => &mut node.upstream_commit,
        "codebase_version" => &mut node.codebase_version,
        _ => unreachable!(),
    };
    if target.is_none() {
        *target = value;
    }
}

fn run_iri(fragment: &str) -> String {
    format!(
        "{ONTOGRAPHIA_QUERY_BASE_IRI}/{}{fragment}",
        percent_encode(RUN_ID)
    )
}

fn canonical_json(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::Null => "null".to_owned(),
        serde_json::Value::Bool(value) => value.to_string(),
        serde_json::Value::Number(value) => value.to_string(),
        serde_json::Value::String(_) => serde_json::to_string(value).unwrap(),
        serde_json::Value::Array(items) => {
            let inner: Vec<String> = items.iter().map(canonical_json).collect();
            format!("[{}]", inner.join(","))
        }
        serde_json::Value::Object(map) => {
            let mut keys: Vec<&str> = map.keys().map(String::as_str).collect();
            keys.sort_unstable();
            let inner: Vec<String> = keys
                .into_iter()
                .map(|key| {
                    format!(
                        "{}:{}",
                        serde_json::to_string(key).unwrap(),
                        canonical_json(&map[key])
                    )
                })
                .collect();
            format!("{{{}}}", inner.join(","))
        }
    }
}

fn sha256_hex(text: &str) -> String {
    let digest = Sha256::digest(text.as_bytes());
    digest
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<Vec<_>>()
        .join("")
}

#[test]
fn referenced_node_iris_and_snapshot_match_committed_priora_export() {
    let run = valid_run();
    let ours = parse_turtle(run.provenance.turtle.as_bytes());
    let priora = parse_turtle(PRIORA_TURTLE);
    let entity = prov("Entity");
    let snapshot = priora_snapshot_iri(SNAPSHOT_ID);
    let node_prefix = format!("{snapshot}/nodes/");

    let our_nodes: BTreeSet<String> = subjects_of_type(&ours, &entity)
        .into_iter()
        .filter(|iri| iri.starts_with(&node_prefix))
        .collect();
    let priora_nodes: BTreeSet<String> = subjects_of_type(&priora, &entity)
        .into_iter()
        .filter(|iri| iri.starts_with(&node_prefix))
        .collect();

    assert!(!our_nodes.is_empty());
    assert_eq!(our_nodes.len(), run.referenced_nodes.len());
    for node_iri in &our_nodes {
        assert!(
            priora_nodes.contains(node_iri),
            "Ontographia node IRI absent from priora export: {node_iri}"
        );
    }
    for subject_set in [
        subjects_of_type(&ours, &entity),
        subjects_of_type(&priora, &entity),
    ] {
        assert!(
            subject_set.contains(&snapshot),
            "snapshot IRI mismatch or missing: {snapshot}"
        );
    }
}

#[test]
fn prov_document_contains_required_terms_values_and_versioned_node_data() {
    let run = valid_run();
    let turtle = run.provenance.turtle.as_str();
    for prefix_line in [
        "@prefix prov: <http://www.w3.org/ns/prov#> .",
        "@prefix priora: <https://edgesentry.io/priora/ontology/lineage#> .",
        "@prefix dcterms: <http://purl.org/dc/terms/> .",
        "@prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> .",
        "@prefix sc: <https://schema.org/> .",
        "@prefix xsd: <http://www.w3.org/2001/XMLSchema#> .",
        "@prefix otg: <https://edgesentry.io/ontographia/ontology/provenance#> .",
    ] {
        assert!(turtle.contains(prefix_line), "missing {prefix_line}");
    }

    let graph = parse_turtle(turtle.as_bytes());
    let entity = prov("Entity");
    let intent_iri = run_iri("#intent");
    let validation_iri = run_iri("#validation");
    let validation_activity_iri = run_iri("#validation-activity");
    let query_iri = run_iri("#query");
    let execution_iri = run_iri("#execution");
    let answer_iri = run_iri("#answer");

    assert!(subjects_of_type(&graph, &entity).contains(&intent_iri));
    assert_eq!(
        one_literal(&graph, &intent_iri, DCTERMS_IDENTIFIER),
        format!("sha256:{}", run.provenance.intent_hash)
    );
    assert_eq!(
        one_literal(&graph, &intent_iri, &otg("contentHash")),
        run.provenance.intent_hash
    );
    let intent_json = canonical_json(&serde_json::to_value(&run.intent).unwrap());
    assert_eq!(
        one_literal(&graph, &intent_iri, &otg("contentJson")),
        intent_json
    );
    assert_eq!(sha256_hex(&intent_json), run.provenance.intent_hash);
    assert_eq!(run.provenance.intent_hash.len(), 64);

    assert_eq!(
        one_literal(&graph, &validation_iri, &otg("validationStatus")),
        "pass"
    );
    assert!(has_triple(
        &graph,
        &validation_iri,
        &prov("wasGeneratedBy"),
        &RdfObject::Iri(validation_activity_iri.clone())
    ));
    assert!(has_triple(
        &graph,
        &validation_activity_iri,
        &prov("used"),
        &RdfObject::Iri(intent_iri)
    ));

    let ontology_iri = run.ontology.source.uri.clone().expect("LinkML source URI");
    assert!(has_triple(
        &graph,
        &validation_activity_iri,
        &prov("used"),
        &RdfObject::Iri(ontology_iri.clone())
    ));
    assert_eq!(
        one_literal(&graph, &ontology_iri, &otg("ontologyFormat")),
        "linkml"
    );
    assert_eq!(
        one_literal(&graph, &ontology_iri, DCTERMS_IDENTIFIER),
        "https://edgesentry.io/priora/lineage"
    );
    assert_eq!(
        one_literal(&graph, &ontology_iri, &otg("ontologyUri")),
        "https://edgesentry.io/priora/lineage"
    );
    assert_eq!(
        one_literal(&graph, &ontology_iri, "https://schema.org/version"),
        "priora-lineage"
    );

    for node in &run.referenced_nodes {
        let node_iri = priora_node_iri(SNAPSHOT_ID, &node.id);
        assert!(subjects_of_type(&graph, &entity).contains(&node_iri));
        assert_eq!(one_literal(&graph, &node_iri, DCTERMS_IDENTIFIER), node.id);
        assert_eq!(
            one_literal(&graph, &node_iri, &otg("snapshotId")),
            SNAPSHOT_ID
        );
        assert!(has_triple(
            &graph,
            &node_iri,
            DCTERMS_IS_PART_OF,
            &RdfObject::Iri(priora_snapshot_iri(SNAPSHOT_ID))
        ));
        if let Some(retrieved_at) = &node.retrieved_at {
            assert!(has_triple(
                &graph,
                &node_iri,
                &prov("generatedAtTime"),
                &typed_literal_object(retrieved_at, XSD_DATE_TIME)
            ));
        }
        if let Some(codebase_version) = &node.codebase_version {
            assert_eq!(
                one_literal(&graph, &node_iri, &priora("codebase_version")),
                *codebase_version
            );
        }
        if let Some(upstream_commit) = &node.upstream_commit {
            assert_eq!(
                one_literal(&graph, &node_iri, &priora("upstream_commit")),
                *upstream_commit
            );
        }
    }

    assert_eq!(
        one_literal(&graph, &query_iri, &otg("cypher")),
        run.emitted.query
    );
    let params_json = canonical_json(&serde_json::to_value(&run.emitted.params).unwrap());
    assert_eq!(
        one_literal(&graph, &query_iri, &otg("parametersJson")),
        params_json
    );
    assert!(has_triple(
        &graph,
        &query_iri,
        &prov("wasDerivedFrom"),
        &RdfObject::Iri(validation_iri)
    ));

    let answer_json = canonical_json(&serde_json::Value::Array(run.answer_rows.clone()));
    assert_eq!(
        one_literal(&graph, &answer_iri, &otg("contentHash")),
        sha256_hex(&answer_json)
    );
    assert!(has_triple(
        &graph,
        &answer_iri,
        &otg("rowCount"),
        &typed_literal_object("4", XSD_INTEGER)
    ));
    assert!(has_triple(
        &graph,
        &answer_iri,
        &prov("generatedAtTime"),
        &typed_literal_object(GENERATED_AT, XSD_DATE_TIME)
    ));
    assert!(has_triple(
        &graph,
        &answer_iri,
        &prov("wasGeneratedBy"),
        &RdfObject::Iri(execution_iri.clone())
    ));

    let tool = ontographia_tool_iri();
    assert!(subjects_of_type(&graph, &prov("SoftwareAgent")).contains(&tool));
    for activity in [validation_activity_iri, execution_iri] {
        assert!(has_triple(
            &graph,
            &activity,
            &prov("wasAssociatedWith"),
            &RdfObject::Iri(tool.clone())
        ));
    }
}

#[test]
fn union_graph_is_connected_from_answer_to_intent_snapshot_node_and_source() {
    let run = valid_run();
    let mut union = parse_turtle(run.provenance.turtle.as_bytes());
    union.extend(parse_turtle(PRIORA_TURTLE));

    let answer = run_iri("#answer");
    let allowed: BTreeSet<String> = [prov("wasGeneratedBy"), prov("wasDerivedFrom"), prov("used")]
        .into_iter()
        .collect();
    let mut seen = BTreeSet::new();
    let mut stack = vec![answer.clone()];
    while let Some(subject) = stack.pop() {
        if !seen.insert(subject.clone()) {
            continue;
        }
        for triple in &union {
            if triple.subject == subject && allowed.contains(&triple.predicate) {
                if let RdfObject::Iri(object) = &triple.object {
                    stack.push(object.clone());
                }
            }
        }
    }

    assert!(seen.contains(&run_iri("#validation")), "missing validation");
    assert!(seen.contains(&run_iri("#intent")), "missing Intent");
    let first_node = priora_node_iri(SNAPSHOT_ID, &run.referenced_nodes[0].id);
    assert!(
        seen.contains(&first_node),
        "missing referenced node {first_node}"
    );
    let snapshot = priora_snapshot_iri(SNAPSHOT_ID);
    assert!(seen.contains(&snapshot), "missing snapshot {snapshot}");
    assert!(
        seen.iter()
            .any(|iri| iri.starts_with("https://huggingface.co/")),
        "no priora source URL reachable from answer"
    );
}

#[test]
fn provenance_emission_is_deterministic_and_matches_committed_golden() {
    let run = valid_run();
    let first = emit_valid_provenance(
        &run.ontology,
        &run.intent,
        &run.referenced_nodes,
        &run.answer_rows,
        RUN_ID,
    );
    let second = emit_valid_provenance(
        &run.ontology,
        &run.intent,
        &run.referenced_nodes,
        &run.answer_rows,
        RUN_ID,
    );
    assert_eq!(first.turtle, second.turtle);
    assert_eq!(first.turtle, GOLDEN_TURTLE);
}

#[test]
fn validation_failure_records_violation_and_never_emits_or_executes_query() {
    let run = valid_run();
    let mut invalid = run.intent.clone();
    invalid.start.class = "NoSuchClass".to_owned();
    let engine = Engine::new(run.ontology.clone());
    let built = engine.build(invalid.clone(), Dialect::Cypher25);
    assert!(matches!(&built, Err(OntographiaError::Validation(_))));

    let mut executed = false;
    if let Ok(emitted) = built {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut conn = load_priora_snapshot(
            &root
                .join("examples/llm/eval/fixtures/priora/snapshot")
                .join(SNAPSHOT_ID),
        )
        .expect("load snapshot");
        execute_readonly(
            &mut conn,
            &emitted.query,
            &serde_json::to_value(&emitted.params).unwrap(),
        );
        executed = true;
    }
    assert!(!executed, "an invalid Intent reached execution");

    let failure = emit_query_provenance(QueryProvenanceInput {
        ontology: &run.ontology,
        intent: &invalid,
        dialect: Dialect::Cypher25,
        snapshot_id: SNAPSHOT_ID,
        referenced_nodes: &run.referenced_nodes,
        answer_rows: &run.answer_rows,
        run_id: Some(RUN_ID),
        generated_at: Some(GENERATED_AT),
    })
    .expect("failure provenance emission");
    assert!(!failure.validation_passed);
    assert!(failure.emitted_query.is_none());
    assert_eq!(
        failure.validation_violation.as_deref(),
        Some("unknown class: NoSuchClass")
    );

    let graph = parse_turtle(failure.turtle.as_bytes());
    let validation = run_iri("#validation");
    assert_eq!(
        one_literal(&graph, &validation, &otg("validationStatus")),
        "fail"
    );
    assert_eq!(
        one_literal(&graph, &validation, &otg("violation")),
        "unknown class: NoSuchClass"
    );
    for fragment in ["#query", "#execution", "#answer"] {
        assert!(
            !graph
                .iter()
                .any(|triple| triple.subject == run_iri(fragment)),
            "failed validation must not emit {fragment}"
        );
    }
    assert!(
        !graph.iter().any(|triple| triple.predicate == otg("cypher")),
        "failed validation must not record Cypher"
    );
    assert!(
        !subjects_of_type(&graph, &prov("Entity"))
            .iter()
            .any(|iri| iri.contains("/nodes/")),
        "failed validation must not record referenced nodes"
    );
}

#[test]
fn emitted_turtle_with_control_characters_in_intent_parses_and_round_trips() {
    let run = valid_run();
    let mut intent = run.intent.clone();
    let weird = "a\u{1}b\u{7f}c\u{0}d";
    intent.filter[0].value = serde_json::json!(weird);
    let provenance = emit_query_provenance(QueryProvenanceInput {
        ontology: &run.ontology,
        intent: &intent,
        dialect: Dialect::Cypher25,
        snapshot_id: SNAPSHOT_ID,
        referenced_nodes: &run.referenced_nodes,
        answer_rows: &run.answer_rows,
        run_id: Some(RUN_ID),
        generated_at: Some(GENERATED_AT),
    })
    .expect("provenance emission");
    assert!(
        !provenance
            .turtle
            .chars()
            .any(|c| (c as u32) < 0x20 && c != '\n' || c == '\u{7f}'),
        "raw control character in Turtle output"
    );
    let graph = parse_turtle(provenance.turtle.as_bytes());
    let content = one_literal(&graph, &run_iri("#intent"), &otg("contentJson"));
    let parsed: serde_json::Value = serde_json::from_str(&content).expect("intent JSON literal");
    assert_eq!(parsed["filter"][0]["value"], serde_json::json!(weird));
    if provenance.validation_passed {
        let cypher_params = one_literal(&graph, &run_iri("#query"), &otg("parametersJson"));
        let params: serde_json::Value =
            serde_json::from_str(&cypher_params).expect("parameters JSON literal");
        assert_eq!(params["param_0"], serde_json::json!(weird));
    }
}
