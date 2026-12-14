use std::fs;
use std::path::{Path, PathBuf};

use ontographia_adapters::{load_ontology, load_ontology_from_path};
use ontographia_core::error::OntographiaError;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("resolve repository root")
}

#[test]
fn standard_formats_load_linkml_samm_shacl_turtle_owl() {
    let root = repo_root();

    // 1. LinkML: all migrated examples load with format == "linkml" and preserve unique keys.
    for rel in [
        "examples/manufacturing.linkml.yaml",
        "examples/movies.linkml.yaml",
        "examples/part_usage.linkml.yaml",
        "examples/link_evidence.linkml.yaml",
        "examples/plm/plm.linkml.yaml",
    ] {
        let ont = load_ontology_from_path(root.join(rel))
            .unwrap_or_else(|e| panic!("LinkML example {rel} failed to load: {e}"));
        assert_eq!(ont.source.format.as_deref(), Some("linkml"), "{rel}");
        assert!(!ont.classes.is_empty(), "{rel}");
    }
    let mfg = load_ontology_from_path(root.join("examples/manufacturing.linkml.yaml")).unwrap();
    for (owner, prop) in [
        ("Product", "sku"),
        ("Part", "part_number"),
        ("Supplier", "name"),
        ("Lot", "lot_id"),
    ] {
        let found = mfg
            .properties
            .iter()
            .find(|p| p.owner_class == owner && p.name == prop)
            .unwrap_or_else(|| panic!("missing {owner}.{prop}"));
        assert!(found.unique, "{owner}.{prop} must be unique");
    }

    // 2. SAMM Aspect Model
    let samm_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/samm/PortDiscoveryService_AspectModel.ttl");
    let samm = load_ontology_from_path(&samm_path).expect("SAMM fixture must load");
    assert_eq!(samm.source.format.as_deref(), Some("samm"));
    assert!(!samm.classes.is_empty());

    // 3. SHACL
    let shacl_ttl = "\
@prefix ex: <http://example.org/ontographia/shacl#> .
@prefix owl: <http://www.w3.org/2002/07/owl#> .
@prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> .
@prefix sh: <http://www.w3.org/ns/shacl#> .
@prefix xsd: <http://www.w3.org/2001/XMLSchema#> .

ex:Part a owl:Class .
ex:partNumber a owl:DatatypeProperty ;
    rdfs:domain ex:Part ;
    rdfs:range xsd:string .
ex:PartShape a sh:NodeShape ;
    sh:targetClass ex:Part ;
    sh:property [
        sh:path ex:partNumber ;
        sh:minCount 1 ;
    ] .
";
    let shacl = load_ontology(shacl_ttl.as_bytes(), Some("part.shacl.ttl"))
        .expect("SHACL fixture must load");
    assert_eq!(shacl.source.format.as_deref(), Some("shacl"));
    assert!(shacl.resolve_class("Part").is_some());
    assert!(!shacl.constraints.is_empty());

    // 4. Turtle / OWL
    let owl = load_ontology_from_path(root.join("examples/manufacturing.owl.ttl"))
        .expect("Turtle/OWL example must load");
    assert_eq!(owl.source.format.as_deref(), Some("turtle_owl"));
    assert!(owl.resolve_class("Product").is_some());
}

#[test]
fn removed_native_yaml_format_fails_with_linkml_migration_error() {
    let legacy_payload = b"\
classes:
  - name: Product
    description: Legacy custom YAML class
properties:
  - name: sku
    owner_class: Product
    datatype: string
";

    for hint in [
        Some("manufacturing.native.yaml"),
        Some("manufacturing.ontographia.yaml"),
        Some("manufacturing.ont.yaml"),
        Some("native_yaml"),
        None,
    ] {
        let err = load_ontology(legacy_payload, hint).expect_err(&format!(
            "legacy custom YAML must fail to load for hint={hint:?}"
        ));
        match err {
            OntographiaError::UnsupportedFormat(msg) => {
                assert!(
                    msg.contains("removed") && msg.contains("LinkML"),
                    "hint={hint:?}: expected migration error pointing to LinkML, got: {msg}"
                );
            }
            other => panic!("hint={hint:?}: expected UnsupportedFormat, got {other:?}"),
        }
    }
}

#[test]
fn repo_guard_forbids_native_yaml_files_and_references() {
    const ALLOWLISTED_FILES: &[&str] = &[
        "crates/ontographia-adapters/src/registry.rs",
        "crates/ontographia-adapters/tests/standard_formats_and_guard.rs",
    ];
    const SKIPPED_DIRS: &[&str] = &[
        ".git",
        "target",
        "node_modules",
        ".venv",
        "__pycache__",
        ".pytest_cache",
        "dist",
        "build",
        "site",
    ];
    const FORBIDDEN_FILE_SUFFIXES: &[&str] = &[".native.yaml", ".ontographia.yaml", ".ont.yaml"];
    const FORBIDDEN_FILE_NAMES: &[&str] = &[
        "native_yaml.rs",
        "proptest_native_yaml.rs",
        "native_ontology.schema.json",
    ];
    const FORBIDDEN_TOKENS: &[&str] = &[
        "native.yaml",
        "native_yaml",
        "NativeYaml",
        "native_ontology.schema.json",
    ];

    fn walk(root: &Path, dir: &Path, violations: &mut Vec<String>) {
        let entries = fs::read_dir(dir).unwrap_or_else(|e| panic!("read_dir {dir:?}: {e}"));
        for entry in entries {
            let entry = entry.expect("dir entry");
            let path = entry.path();
            let file_name = entry.file_name();
            let name = file_name.to_string_lossy();

            if path.is_dir() {
                if SKIPPED_DIRS.contains(&name.as_ref()) {
                    continue;
                }
                walk(root, &path, violations);
                continue;
            }

            let rel = path
                .strip_prefix(root)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");

            if FORBIDDEN_FILE_NAMES.contains(&name.as_ref())
                || FORBIDDEN_FILE_SUFFIXES.iter().any(|s| name.ends_with(s))
            {
                violations.push(format!("forbidden file: {rel}"));
                continue;
            }

            if ALLOWLISTED_FILES.contains(&rel.as_str()) {
                continue;
            }

            let Ok(bytes) = fs::read(&path) else {
                continue;
            };
            let Ok(text) = std::str::from_utf8(&bytes) else {
                continue;
            };
            for (idx, line) in text.lines().enumerate() {
                for token in FORBIDDEN_TOKENS {
                    if line.contains(token) {
                        violations.push(format!("{rel}:{}: contains `{token}`", idx + 1));
                    }
                }
            }
        }
    }

    let root = repo_root();
    let mut violations = Vec::new();
    walk(&root, &root, &mut violations);

    assert!(
        violations.is_empty(),
        "found reintroduced legacy native YAML files or references:\n{}",
        violations.join("\n")
    );
}
