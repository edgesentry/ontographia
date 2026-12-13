use std::path::PathBuf;

use ontographia_adapters::load_ontology_from_path;
use ontographia_core::emit::Dialect;
use ontographia_core::engine::Engine;
use ontographia_core::intent::{
    Direction, FilterExpr, FilterOp, Intent, NodeRef, ReturnItem, TraverseStep,
};

fn sample_intent() -> Intent {
    Intent {
        start: NodeRef {
            class: "Product".into(),
            alias: "product".into(),
        },
        traverse: vec![
            TraverseStep {
                relationship: "has_part".into(),
                direction: Direction::Out,
                to: NodeRef {
                    class: "Part".into(),
                    alias: "part".into(),
                },
                alias: None,
                min_hops: None,
                max_hops: None,
            },
            TraverseStep {
                relationship: "supplied_by".into(),
                direction: Direction::Out,
                to: NodeRef {
                    class: "Supplier".into(),
                    alias: "supplier".into(),
                },
                alias: None,
                min_hops: None,
                max_hops: None,
            },
        ],
        filter: vec![FilterExpr {
            alias: "product".into(),
            property: "sku".into(),
            op: FilterOp::Eq,
            value: serde_json::json!("SPX-100"),
        }],
        not_exists: vec![],
        r#return: vec![ReturnItem {
            alias: "supplier".into(),
            property: Some("name".into()),
            aggregate: None,
            as_name: Some("supplier_name".into()),
        }],
        order_by: None,
        limit: Some(20),
        skip: None,
        optional: false,
        distinct: false,
    }
}

fn example_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples")
        .join(name)
}

#[test]
fn end_to_end_native_yaml_cypher25() {
    let ontology = load_ontology_from_path(example_path("manufacturing.native.yaml")).unwrap();
    let engine = Engine::new(ontology);
    let emitted = engine.build(sample_intent(), Dialect::Cypher25).unwrap();
    assert!(emitted.query.starts_with("CYPHER 25"));
    assert!(emitted.query.contains("FILTER product.sku = $param_0"));
    assert_eq!(
        emitted.params.get("param_0"),
        Some(&serde_json::json!("SPX-100"))
    );
}

/// An Intent without `not_exists` keeps the exact 0.1.9 output (line layout,
/// clause order, parameter names).
#[test]
fn intent_without_not_exists_is_byte_identical_to_0_1_9() {
    let ontology = load_ontology_from_path(example_path("manufacturing.native.yaml")).unwrap();
    let engine = Engine::new(ontology);
    let emitted = engine.build(sample_intent(), Dialect::Cypher25).unwrap();
    assert_eq!(
        emitted.query,
        "CYPHER 25\n\
         MATCH (product:Product)-[:has_part]->(part:Part)-[:supplied_by]->(supplier:Supplier)\n\
         FILTER product.sku = $param_0\n\
         RETURN supplier.name AS supplier_name\n\
         LIMIT 20"
    );
    assert_eq!(
        emitted.params.keys().cloned().collect::<Vec<_>>(),
        vec!["param_0".to_string()]
    );
    assert_eq!(
        emitted.params.get("param_0"),
        Some(&serde_json::json!("SPX-100"))
    );
}

#[test]
fn end_to_end_turtle_owl() {
    let ontology = load_ontology_from_path(example_path("manufacturing.owl.ttl")).unwrap();
    let engine = Engine::new(ontology);
    let emitted = engine.build(sample_intent(), Dialect::Cypher25).unwrap();
    assert!(emitted.query.contains("Product"));
    assert!(emitted.query.contains("has_part"));
}

#[test]
fn end_to_end_jsonld() {
    let ontology = load_ontology_from_path(example_path("manufacturing.jsonld")).unwrap();
    let engine = Engine::new(ontology);
    let emitted = engine.build(sample_intent(), Dialect::Cypher25).unwrap();
    assert!(emitted.query.contains("RETURN"));
}

#[test]
fn end_to_end_linkml() {
    let ontology = load_ontology_from_path(example_path("manufacturing.linkml.yaml")).unwrap();
    let engine = Engine::new(ontology);
    let emitted = engine.build(sample_intent(), Dialect::Cypher25).unwrap();
    assert!(emitted.query.contains("LIMIT 20"));
}

fn not_exists_intent() -> serde_json::Value {
    let bytes = std::fs::read(example_path("part_usage_not_exists.json")).unwrap();
    serde_json::from_slice(&bytes).unwrap()
}

#[test]
fn not_exists_cypher25_end_to_end() {
    let ontology = load_ontology_from_path(example_path("part_usage.native.yaml")).unwrap();
    let engine = Engine::new(ontology);
    let emitted = engine
        .build_from_json(&not_exists_intent(), Dialect::Cypher25)
        .unwrap();

    assert_eq!(
        emitted.query,
        "CYPHER 25\n\
         MATCH (part:Part)\n\
         FILTER part.category_slug = $param_0 AND NOT EXISTS { MATCH (u:Usage)-[:USES_ITEM]->(part) FILTER u.match_method = $param_1 }\n\
         RETURN part.name AS part\n\
         LIMIT 200"
    );
    assert_eq!(emitted.params.len(), 2);
    assert_eq!(
        emitted.params.get("param_0"),
        Some(&serde_json::json!("fasteners-and-hardware"))
    );
    assert_eq!(
        emitted.params.get("param_1"),
        Some(&serde_json::json!("exact"))
    );
}

#[test]
fn not_exists_cypher5_end_to_end() {
    let ontology = load_ontology_from_path(example_path("part_usage.native.yaml")).unwrap();
    let engine = Engine::new(ontology);
    let emitted = engine
        .build_from_json(&not_exists_intent(), Dialect::Cypher5)
        .unwrap();

    assert_eq!(
        emitted.query,
        "CYPHER 5\n\
         MATCH (part:Part)\n\
         WHERE part.category_slug = $param_0 AND NOT EXISTS { MATCH (u:Usage)-[:USES_ITEM]->(part) WHERE u.match_method = $param_1 }\n\
         RETURN part.name AS part\n\
         LIMIT 200"
    );
    assert!(!emitted.query.contains("FILTER"), "{}", emitted.query);
}

#[test]
fn dialect_cypher5_uses_where() {
    let ontology = load_ontology_from_path(example_path("manufacturing.native.yaml")).unwrap();
    let engine = Engine::new(ontology);
    let emitted = engine.build(sample_intent(), Dialect::Cypher5).unwrap();
    assert!(emitted.query.starts_with("CYPHER 5"));
    assert!(emitted.query.contains("WHERE "));
}

#[test]
fn dialect_gql_prefix() {
    let ontology = load_ontology_from_path(example_path("manufacturing.native.yaml")).unwrap();
    let engine = Engine::new(ontology);
    let emitted = engine.build(sample_intent(), Dialect::Gql).unwrap();
    assert!(emitted.query.starts_with("SESSION SET QUERY LANGUAGE GQL"));
}

#[test]
fn neo4j_cypher25_query_shape() {
    let ontology = load_ontology_from_path(example_path("manufacturing.native.yaml")).unwrap();
    let engine = Engine::new(ontology);
    let emitted = engine.build(sample_intent(), Dialect::Cypher25).unwrap();

    let lines: Vec<&str> = emitted.query.lines().collect();
    assert_eq!(lines[0], "CYPHER 25");
    assert!(lines[1].starts_with("MATCH"));
    assert!(lines.iter().any(|l| l.starts_with("FILTER")));
    assert!(lines.iter().any(|l| l.starts_with("RETURN")));
    assert!(lines.iter().any(|l| l.starts_with("LIMIT")));
    assert!(!emitted.query.contains(";"));
    for (key, _) in &emitted.params {
        assert!(emitted.query.contains(&format!("${}", key)));
    }
}

// --- Issue #190: properties of a traversed relationship.

fn link_evidence_intent() -> serde_json::Value {
    let bytes = std::fs::read(example_path("link_evidence_intent.json")).unwrap();
    serde_json::from_slice(&bytes).unwrap()
}

fn link_evidence_engine() -> Engine {
    let ontology = load_ontology_from_path(example_path("link_evidence.native.yaml")).unwrap();
    Engine::new(ontology)
}

#[test]
fn link_evidence_cypher25_end_to_end() {
    let engine = link_evidence_engine();
    let emitted = engine
        .build_from_json(&link_evidence_intent(), Dialect::Cypher25)
        .unwrap();

    assert_eq!(
        emitted.query,
        "CYPHER 25\n\
         MATCH (d:Dataset)-[link:uses]->(robot:Robot)\n\
         FILTER robot.id = $param_0\n\
         RETURN d.id AS dataset, link.asserting_source AS source\n\
         ORDER BY link.asserting_source ASC"
    );
    // The filter value stays parameter-bound; the query string carries only
    // the placeholder.
    assert_eq!(
        emitted.params.keys().cloned().collect::<Vec<_>>(),
        vec!["param_0".to_string()]
    );
    assert_eq!(
        emitted.params.get("param_0"),
        Some(&serde_json::json!("so101"))
    );
    assert!(!emitted.query.contains("so101"));
}

#[test]
fn link_evidence_cypher5_end_to_end() {
    let engine = link_evidence_engine();
    let emitted = engine
        .build_from_json(&link_evidence_intent(), Dialect::Cypher5)
        .unwrap();

    assert_eq!(
        emitted.query,
        "CYPHER 5\n\
         MATCH (d:Dataset)-[link:uses]->(robot:Robot)\n\
         WHERE robot.id = $param_0\n\
         RETURN d.id AS dataset, link.asserting_source AS source\n\
         ORDER BY link.asserting_source ASC"
    );
    assert!(!emitted.query.contains("FILTER"), "{}", emitted.query);
    assert_eq!(
        emitted.params.get("param_0"),
        Some(&serde_json::json!("so101"))
    );
}

#[test]
fn link_evidence_gql_keeps_the_cypher25_body() {
    let engine = link_evidence_engine();
    let emitted = engine
        .build_from_json(&link_evidence_intent(), Dialect::Gql)
        .unwrap();

    assert_eq!(
        emitted.query,
        "SESSION SET QUERY LANGUAGE GQL\n\
         MATCH (d:Dataset)-[link:uses]->(robot:Robot)\n\
         FILTER robot.id = $param_0\n\
         RETURN d.id AS dataset, link.asserting_source AS source\n\
         ORDER BY link.asserting_source ASC"
    );
}

#[test]
fn link_evidence_unknown_relationship_property_is_rejected() {
    let engine = link_evidence_engine();
    let mut intent = link_evidence_intent();
    intent["return"][1]["property"] = serde_json::json!("asserting_sourcee");
    let err = engine
        .build_from_json(&intent, Dialect::Cypher25)
        .unwrap_err();
    assert_eq!(
        err.to_string(),
        "validation error: unknown property 'asserting_sourcee' on relationship 'uses'"
    );
}

// --- Issue #218: LinkML relationship properties match native_yaml end to end.

fn link_evidence_linkml_engine() -> Engine {
    let ontology = load_ontology_from_path(example_path("link_evidence.linkml.yaml")).unwrap();
    assert_eq!(ontology.source.format.as_deref(), Some("linkml"));
    Engine::new(ontology)
}

#[test]
fn link_evidence_linkml_matches_native_yaml_across_dialects() {
    let native_engine = link_evidence_engine();
    let linkml_engine = link_evidence_linkml_engine();
    let intent = link_evidence_intent();

    for dialect in [Dialect::Cypher25, Dialect::Cypher5, Dialect::Gql] {
        let native_emitted = native_engine.build_from_json(&intent, dialect).unwrap();
        let linkml_emitted = linkml_engine.build_from_json(&intent, dialect).unwrap();
        assert_eq!(linkml_emitted.query, native_emitted.query, "{dialect:?}");
        assert_eq!(linkml_emitted.params, native_emitted.params, "{dialect:?}");
    }
}

#[test]
fn link_evidence_linkml_filters_and_returns_relationship_properties() {
    let engine = link_evidence_linkml_engine();
    let intent = serde_json::json!({
        "start": { "class": "Dataset", "alias": "d" },
        "traverse": [
            {
                "relationship": "uses",
                "direction": "out",
                "alias": "link",
                "to": { "class": "Robot", "alias": "robot" }
            }
        ],
        "filter": [
            {
                "alias": "link",
                "property": "asserting_source",
                "op": "eq",
                "value": "https://example.org/source/1"
            }
        ],
        "return": [
            { "alias": "d", "property": "id", "as_name": "dataset" },
            { "alias": "link", "property": "asserting_source", "as_name": "source" },
            { "alias": "link", "property": "retrieved_at", "as_name": "retrieved_at" }
        ]
    });

    let emitted = engine.build_from_json(&intent, Dialect::Cypher25).unwrap();
    assert_eq!(
        emitted.query,
        "CYPHER 25\n\
         MATCH (d:Dataset)-[link:uses]->(robot:Robot)\n\
         FILTER link.asserting_source = $param_0\n\
         RETURN d.id AS dataset, link.asserting_source AS source, link.retrieved_at AS retrieved_at"
    );
    assert_eq!(
        emitted.params.get("param_0"),
        Some(&serde_json::json!("https://example.org/source/1"))
    );
    assert!(!emitted.query.contains("https://example.org/source/1"));
}

#[test]
fn link_evidence_linkml_rejects_unknown_relationship_property() {
    let engine = link_evidence_linkml_engine();
    let mut intent = link_evidence_intent();
    intent["return"][1]["property"] = serde_json::json!("asserting_sourcee");
    let err = engine
        .build_from_json(&intent, Dialect::Cypher25)
        .unwrap_err();
    assert_eq!(
        err.to_string(),
        "validation error: unknown property 'asserting_sourcee' on relationship 'uses'"
    );
}

/// The pre-existing sample Intent keeps its exact compiled string (no
/// relationship aliases, no output change).
#[test]
fn manufacturing_sample_intent_string_is_unchanged() {
    let ontology = load_ontology_from_path(example_path("manufacturing.native.yaml")).unwrap();
    let engine = Engine::new(ontology);
    let emitted = engine.build(sample_intent(), Dialect::Cypher25).unwrap();
    assert_eq!(
        emitted.query,
        "CYPHER 25\n\
         MATCH (product:Product)-[:has_part]->(part:Part)-[:supplied_by]->(supplier:Supplier)\n\
         FILTER product.sku = $param_0\n\
         RETURN supplier.name AS supplier_name\n\
         LIMIT 20"
    );
}
