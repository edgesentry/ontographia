use super::*;
use crate::com::{ClassDef, PropertyDef, RelDef, RelDirection, SourceMetadata};
use crate::intent::{Direction, FilterExpr, FilterOp, NodeRef, TraverseStep};
use indexmap::IndexMap;

#[test]
fn sha256_matches_standard_test_vectors() {
    assert_eq!(
        sha256_hex(b""),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
    assert_eq!(
        sha256_hex(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
}

#[test]
fn canonical_json_sorts_object_keys_recursively() {
    let value = serde_json::json!({
        "z": {"b": 1, "a": 2},
        "a": 1
    });
    assert_eq!(
        canonical_json_value(&value),
        "{\"a\":1,\"z\":{\"a\":2,\"b\":1}}"
    );
}

#[test]
fn percent_encoding_matches_priora_byte_rules() {
    assert_eq!(percent_encode("abcXYZ019-_.~"), "abcXYZ019-_.~");
    assert_eq!(percent_encode("a/b"), "a%2Fb");
    assert_eq!(percent_encode("a b"), "a%20b");
    assert_eq!(percent_encode("é"), "%C3%A9");
    assert_eq!(
        percent_encode("\u{673a}\u{5668}\u{4eba}"),
        "%E6%9C%BA%E5%99%A8%E4%BA%BA"
    );
}

#[test]
fn node_without_versions_is_recorded_without_version_properties() {
    let ontology = tiny_ontology();
    let intent = tiny_intent();
    let node = ReferencedNode::new("robot/one");
    let prov = emit_query_provenance(QueryProvenanceInput {
        ontology: &ontology,
        intent: &intent,
        dialect: Dialect::Cypher25,
        snapshot_id: "snapshot one",
        referenced_nodes: &[node],
        answer_rows: &[serde_json::json!({"id": "robot/one"})],
        run_id: Some("fixed-run"),
        generated_at: Some("2026-01-01T00:00:00Z"),
    })
    .expect("provenance");
    let node_iri = priora_node_iri("snapshot one", "robot/one");
    let block = subject_block(&prov.turtle, &node_iri);
    assert!(
        block.contains("dcterms:identifier \"robot/one\""),
        "{block}"
    );
    assert!(block.contains("otg:snapshotId \"snapshot one\""), "{block}");
    assert!(
        block.contains(&format!(
            "dcterms:isPartOf <{}>",
            priora_snapshot_iri("snapshot one")
        )),
        "{block}"
    );
    assert!(!block.contains(PROV_GENERATED_AT_TIME), "{block}");
    assert!(!block.contains(PRIORA_UPSTREAM_COMMIT), "{block}");
    assert!(!block.contains(PRIORA_CODEBASE_VERSION), "{block}");
}

#[test]
fn node_with_upstream_commit_is_recorded_with_priora_slot() {
    let ontology = tiny_ontology();
    let intent = tiny_intent();
    let mut node = ReferencedNode::new("robot/one");
    node.upstream_commit = Some("aec17bbc256d1a7342d53aaa4950595d4c30b40d".to_owned());
    let prov = emit_query_provenance(QueryProvenanceInput {
        ontology: &ontology,
        intent: &intent,
        dialect: Dialect::Cypher25,
        snapshot_id: "snapshot one",
        referenced_nodes: &[node],
        answer_rows: &[serde_json::json!({"id": "robot/one"})],
        run_id: Some("fixed-run"),
        generated_at: Some("2026-01-01T00:00:00Z"),
    })
    .expect("provenance");
    let node_iri = priora_node_iri("snapshot one", "robot/one");
    let block = subject_block(&prov.turtle, &node_iri);
    assert!(
        block.contains("priora:upstream_commit \"aec17bbc256d1a7342d53aaa4950595d4c30b40d\""),
        "{block}"
    );
}

#[test]
fn turtle_literal_escapes_quotes_newlines_and_backslashes_in_cypher() {
    let raw = "MATCH (n) WHERE n.x = \"a\\b\"\nRETURN n";
    assert_eq!(
        escape_turtle_literal(raw),
        "MATCH (n) WHERE n.x = \\\"a\\\\b\\\"\\nRETURN n"
    );
}

#[test]
fn validation_failure_omits_query_execution_answer_and_nodes() {
    let ontology = tiny_ontology();
    let mut intent = tiny_intent();
    intent.start.class = "Unknown".to_owned();
    let prov = emit_query_provenance(QueryProvenanceInput {
        ontology: &ontology,
        intent: &intent,
        dialect: Dialect::Cypher25,
        snapshot_id: "snapshot",
        referenced_nodes: &[ReferencedNode::new("robot/one")],
        answer_rows: &[serde_json::json!({"id": "robot/one"})],
        run_id: Some("fixed-run"),
        generated_at: Some("2026-01-01T00:00:00Z"),
    })
    .expect("provenance");
    assert!(!prov.validation_passed);
    assert!(prov.emitted_query.is_none());
    assert_eq!(
        prov.validation_violation.as_deref(),
        Some("unknown class: Unknown")
    );
    assert!(prov.turtle.contains("otg:validationStatus \"fail\""));
    assert!(prov
        .turtle
        .contains("otg:violation \"unknown class: Unknown\""));
    assert!(!prov.turtle.contains("#query>"));
    assert!(!prov.turtle.contains("#execution>"));
    assert!(!prov.turtle.contains("#answer>"));
    assert!(!prov.turtle.contains("robot%2Fone"));
}

#[test]
fn metadata_intent_projects_declared_node_fields_sorted_by_alias() {
    let ontology = tiny_ontology();
    let mut intent = tiny_intent();
    intent.traverse.push(TraverseStep {
        relationship: "uses".to_owned(),
        direction: Direction::Out,
        from: None,
        to: NodeRef {
            class: "Robot".to_owned(),
            alias: "zz_robot".to_owned(),
        },
        alias: None,
        min_hops: None,
        max_hops: None,
    });
    let metadata = referenced_node_metadata_intent(&ontology, &intent);
    let columns: Vec<&str> = metadata
        .r#return
        .iter()
        .filter_map(|item| item.as_name.as_deref())
        .collect();
    assert_eq!(
        columns,
        vec![
            "dataset__id",
            "dataset__retrieved_at",
            "dataset__codebase_version",
            "zz_robot__id",
            "zz_robot__retrieved_at"
        ]
    );
    assert!(metadata.distinct);
    assert_eq!(metadata.filter, intent.filter);
    assert_eq!(metadata.traverse, intent.traverse);
}

fn tiny_ontology() -> CanonicalOntology {
    CanonicalOntology {
        classes: vec![
            ClassDef {
                name: "Dataset".to_owned(),
                iri: None,
                super_classes: vec![],
                description: None,
                irdi: None,
                exact_mappings: vec![],
            },
            ClassDef {
                name: "Robot".to_owned(),
                iri: None,
                super_classes: vec![],
                description: None,
                irdi: None,
                exact_mappings: vec![],
            },
        ],
        relationships: vec![RelDef {
            name: "uses".to_owned(),
            iri: None,
            from_class: Some("Dataset".to_owned()),
            to_class: Some("Robot".to_owned()),
            direction: RelDirection::Out,
            properties: vec![],
        }],
        properties: vec![
            PropertyDef {
                name: "id".to_owned(),
                iri: None,
                owner_class: "Dataset".to_owned(),
                datatype: crate::com::Datatype::String,
                required: true,
                unique: true,
                identifier: true,
                unit: None,
                irdi: None,
                exact_mappings: vec![],
            },
            PropertyDef {
                name: "retrieved_at".to_owned(),
                iri: None,
                owner_class: "Dataset".to_owned(),
                datatype: crate::com::Datatype::DateTime,
                required: false,
                unique: false,
                identifier: false,
                unit: None,
                irdi: None,
                exact_mappings: vec![],
            },
            PropertyDef {
                name: "codebase_version".to_owned(),
                iri: None,
                owner_class: "Dataset".to_owned(),
                datatype: crate::com::Datatype::String,
                required: false,
                unique: false,
                identifier: false,
                unit: None,
                irdi: None,
                exact_mappings: vec![],
            },
            PropertyDef {
                name: "id".to_owned(),
                iri: None,
                owner_class: "Robot".to_owned(),
                datatype: crate::com::Datatype::String,
                required: true,
                unique: true,
                identifier: true,
                unit: None,
                irdi: None,
                exact_mappings: vec![],
            },
            PropertyDef {
                name: "retrieved_at".to_owned(),
                iri: None,
                owner_class: "Robot".to_owned(),
                datatype: crate::com::Datatype::DateTime,
                required: false,
                unique: false,
                identifier: false,
                unit: None,
                irdi: None,
                exact_mappings: vec![],
            },
        ],
        constraints: vec![],
        namespaces: IndexMap::new(),
        source: SourceMetadata::default(),
    }
}

fn tiny_intent() -> Intent {
    Intent {
        start: NodeRef {
            class: "Dataset".to_owned(),
            alias: "dataset".to_owned(),
        },
        traverse: vec![],
        filter: vec![FilterExpr {
            alias: "dataset".to_owned(),
            property: "id".to_owned(),
            op: FilterOp::Eq,
            value: serde_json::json!("x"),
        }],
        not_exists: vec![],
        r#return: vec![ReturnItem {
            alias: "dataset".to_owned(),
            property: Some("id".to_owned()),
            aggregate: None,
            as_name: Some("id".to_owned()),
        }],
        order_by: None,
        limit: None,
        skip: None,
        optional: false,
        distinct: false,
    }
}

fn subject_block(turtle: &str, iri: &str) -> String {
    let marker = format!("<{iri}>");
    let start = turtle
        .match_indices(&marker)
        .find_map(|(index, _)| {
            (index == 0 || turtle.as_bytes()[index - 1] == b'\n').then_some(index)
        })
        .unwrap_or_else(|| panic!("missing subject {iri}"));
    let rest = &turtle[start..];
    let end = rest.find(" .\n").map(|idx| idx + 3).unwrap_or(rest.len());
    rest[..end].to_owned()
}

#[test]
fn turtle_literal_escapes_control_characters_as_uxxxx() {
    let raw = "a\u{1}b\u{0}c\u{8}d\u{c}e\u{1f}f\u{7f}g\n\r\t\"\\";
    assert_eq!(
        escape_turtle_literal(raw),
        "a\\u0001b\\u0000c\\u0008d\\u000Ce\\u001Ff\\u007Fg\\n\\r\\t\\\"\\\\"
    );
}
