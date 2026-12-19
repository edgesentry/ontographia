mod large_snapshot_gold;

use large_snapshot_gold::queries::independent_rows;
use large_snapshot_gold::specs::specs;
use large_snapshot_gold::tables::{read_parquet_json_rows, PrioraTables};
use ontographia_adapters::load_ontology_from_path;
use ontographia_core::emit::Dialect;
use ontographia_core::engine::Engine;
use ontographia_core::intent::Intent;
use ontographia_integration_tests::{execute_readonly, load_priora_snapshot};
use serde_json::{Map, Value as JsonValue};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::PathBuf;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn snapshot_dir() -> PathBuf {
    repo_root().join("examples/llm/eval/fixtures/priora/snapshot/large-20261218")
}

fn comparison_dir() -> PathBuf {
    repo_root().join("examples/llm/eval/fixtures/comparison")
}

fn sha256_file(path: &std::path::Path) -> String {
    let bytes = std::fs::read(path).unwrap_or_else(|err| panic!("read {}: {err}", path.display()));
    let digest = Sha256::digest(&bytes);
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn read_json(path: &std::path::Path) -> JsonValue {
    let text = std::fs::read_to_string(path)
        .unwrap_or_else(|err| panic!("read {}: {err}", path.display()));
    serde_json::from_str(&text).unwrap_or_else(|err| panic!("parse {}: {err}", path.display()))
}

#[test]
fn fixture_metadata_checksums_and_counts_are_valid() {
    let dir = snapshot_dir();
    let metadata = read_json(&dir.join("fixture_metadata.json"));
    let manifest = read_json(&dir.join("manifest.json"));
    assert_eq!(metadata["snapshot_id"], "large-20261218");
    assert_eq!(manifest["snapshot_id"], metadata["snapshot_id"]);
    assert!(metadata["attribution"].as_str().is_some_and(|text| {
        text.contains("Apache-2.0") && text.contains("edgesentry/priora")
    }));

    let files = metadata["files"].as_object().expect("files object");
    for name in [
        "manifest.json",
        "nodes.parquet",
        "edges.parquet",
        "conflicts.parquet",
        "skipped.parquet",
        "attribution.json",
    ] {
        let entry = files.get(name).unwrap_or_else(|| panic!("missing checksum for {name}"));
        let path = dir.join(name);
        assert_eq!(
            entry["sha256"].as_str().expect("sha256 string"),
            sha256_file(&path),
            "checksum mismatch for {name}"
        );
        assert_eq!(
            entry["bytes"].as_u64().expect("byte count"),
            std::fs::metadata(&path).expect("file metadata").len(),
            "byte count mismatch for {name}"
        );
    }

    let counts = &metadata["counts"];
    assert_eq!(counts["nodes"], 24_969);
    assert_eq!(counts["edges"], 24_955);
    assert_eq!(counts["robots"], 22);
    assert_eq!(counts["conflicts"], 208);
    assert_eq!(counts["skipped"], 14_831);
    assert!(counts["nodes"].as_u64().expect("node count") >= 10_000);
    assert!(counts["edges"].as_u64().expect("edge count") >= 5_000);
    assert!(counts["robots"].as_u64().expect("robot count") >= 20);
    assert_eq!(counts["node_counts"], manifest["node_counts"]);
    assert_eq!(counts["edge_counts"], manifest["edge_counts"]);
    for (table_name, table) in manifest["tables"].as_object().expect("tables object") {
        assert_eq!(
            files[table_name]["rows"], table["rows"],
            "manifest row count mismatch for {table_name}"
        );
    }
    assert_eq!(
        read_parquet_json_rows(&dir.join("skipped.parquet")).len(),
        14_831
    );
    assert_eq!(
        read_parquet_json_rows(&dir.join("conflicts.parquet")).len(),
        208
    );

    let tables = PrioraTables::load(&dir);
    assert_eq!(tables.nodes.len() as u64, counts["nodes"].as_u64().unwrap());
    assert_eq!(tables.edges.len() as u64, counts["edges"].as_u64().unwrap());
    assert_eq!(
        tables.nodes_of_kind("Robot").count() as u64,
        counts["robots"].as_u64().unwrap()
    );
    assert_eq!(tables.nodes_of_kind("Robot").count(), 22);
}

fn gold_check_map() -> BTreeMap<String, Vec<Map<String, JsonValue>>> {
    let doc = read_json(&comparison_dir().join("lerobot_mujoco_large_gold_checks.json"));
    doc["checks"]
        .as_array()
        .expect("checks array")
        .iter()
        .map(|check| {
            let rows = check["gold_rows"]
                .as_array()
                .expect("gold rows array")
                .iter()
                .map(|row| row.as_object().expect("gold row object").clone())
                .collect();
            (
                check["id"].as_str().expect("check id").to_owned(),
                rows,
            )
        })
        .collect()
}

fn question_intent_map() -> BTreeMap<String, JsonValue> {
    let doc = read_json(&comparison_dir().join("lerobot_mujoco_large_questions.json"));
    assert_eq!(doc["snapshot_id"], "large-20261218");
    doc["questions"]
        .as_array()
        .expect("questions array")
        .iter()
        .map(|question| {
            (
                question["id"].as_str().expect("question id").to_owned(),
                question["intent"].clone(),
            )
        })
        .collect()
}

#[test]
fn independent_parquet_rows_match_committed_gold_checks() {
    let tables = PrioraTables::load(&snapshot_dir());
    let checks = gold_check_map();
    assert_eq!(checks.len(), 32);
    assert_eq!(specs().len(), 32);
    for spec in specs() {
        assert!(!spec.question.is_empty());
        assert!(matches!(
            spec.category,
            "single_hop" | "multi_hop" | "filter" | "aggregation"
        ));
        let independent = independent_rows(&tables, spec.id);
        assert!(
            !independent.is_empty(),
            "{} must have a non-empty reference answer",
            spec.id
        );
        assert_eq!(
            checks.get(spec.id).unwrap_or_else(|| panic!("missing check for {}", spec.id)),
            &independent,
            "independent Parquet rows differ for {}",
            spec.id
        );
    }
}

#[test]
fn gold_intents_compile_and_match_independent_parquet_rows_on_relate() {
    let root = repo_root();
    let ontology = load_ontology_from_path(
        root.join("examples/llm/eval/fixtures/priora/lineage_large.linkml.yaml"),
    )
    .expect("load large lineage ontology");
    let engine = Engine::new(ontology);
    let mut conn = load_priora_snapshot(&snapshot_dir()).expect("load large priora snapshot");
    let tables = PrioraTables::load(&snapshot_dir());
    let intents = question_intent_map();
    let checks = gold_check_map();

    for spec in specs() {
        let intent_json = intents
            .get(spec.id)
            .unwrap_or_else(|| panic!("missing committed Intent for {}", spec.id));
        assert_eq!(
            intent_json, &spec.intent,
            "committed Intent differs from the reviewed question spec for {}",
            spec.id
        );
        let intent: Intent = serde_json::from_value(intent_json.clone())
            .unwrap_or_else(|err| panic!("parse Intent for {}: {err}", spec.id));
        let emitted = engine
            .build(intent, Dialect::Cypher25)
            .unwrap_or_else(|err| panic!("compile Intent for {}: {err}", spec.id));
        let params_json = serde_json::to_value(&emitted.params).expect("serialize params");
        let result = execute_readonly(&mut conn, &emitted.query, &params_json);
        assert_eq!(result["ok"], true, "Relate execution failed for {}: {result}", spec.id);
        let actual: Vec<Map<String, JsonValue>> = result["rows"]
            .as_array()
            .expect("rows array")
            .iter()
            .map(|row| row.as_object().expect("row object").clone())
            .collect();
        let independent = independent_rows(&tables, spec.id);
        assert_eq!(
            &actual,
            checks.get(spec.id).expect("gold check rows"),
            "Relate rows differ from committed Parquet rows for {}",
            spec.id
        );
        assert_eq!(
            actual, independent,
            "Relate rows differ from independent Parquet rows for {}",
            spec.id
        );
    }
}
