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
        Some("manufacturing.native.yml"),
        Some("manufacturing.ontographia.yaml"),
        Some("manufacturing.ont.yaml"),
        Some("native_yaml"),
        Some("native-yaml"),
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

fn is_allowed_line(rel: &str, line: &str) -> bool {
    let trimmed = line.trim();
    match rel {
        "crates/ontographia-adapters/src/registry.rs" => {
            const REGISTRY_ALLOWED_LINES: &[&str] = &[
                r#""the custom native YAML ontology format (`.native.yaml`, `.ontographia.yaml`, `.ont.yaml`, \"#,
                r#"`native_yaml`) has been removed; migrate your ontology to LinkML (`.linkml.yaml`) or \"#,
                r#"lower == "native_yaml""#,
                r#"|| lower == "native-yaml""#,
                r#"|| lower.ends_with(".native.yaml")"#,
                r#"|| lower.ends_with(".native.yml")"#,
            ];
            REGISTRY_ALLOWED_LINES.contains(&trimmed)
        }
        "examples/llm/eval/baselines/track_b_schema_convert.json" => {
            trimmed.starts_with("\"ontology_path\": \"") && trimmed.ends_with(".native.yaml\",")
        }
        _ => false,
    }
}

fn scan_repo_for_legacy_yaml(root: &Path) -> Vec<String> {
    const SELF_GUARD_FILE: &str = "crates/ontographia-adapters/tests/standard_formats_and_guard.rs";
    const SKIPPED_REL_DIRS: &[&str] = &[
        ".git",
        "target",
        "dist",
        "build",
        "site",
        ".venv",
        "bindings/typescript/dist",
        "bindings/wasm/dist",
    ];
    const SKIPPED_ANY_DEPTH_DIRS: &[&str] = &["node_modules", "__pycache__", ".pytest_cache"];
    const FORBIDDEN_FILE_SUFFIXES_LOWER: &[&str] = &[
        ".native.yaml",
        ".native.yml",
        ".ontographia.yaml",
        ".ont.yaml",
    ];
    const FORBIDDEN_FILE_NAMES_LOWER: &[&str] = &[
        "native_yaml.rs",
        "proptest_native_yaml.rs",
        "native_ontology.schema.json",
    ];
    const FORBIDDEN_TOKENS_LOWER: &[&str] = &[
        "native.yaml",
        "native.yml",
        "native_yaml",
        "native-yaml",
        "nativeyaml",
        "native_ontology.schema.json",
    ];

    fn walk(root: &Path, dir: &Path, violations: &mut Vec<String>) {
        let entries = fs::read_dir(dir).unwrap_or_else(|e| panic!("read_dir {dir:?}: {e}"));
        for entry in entries {
            let entry = entry.expect("dir entry");
            let path = entry.path();
            let file_name = entry.file_name();
            let name = file_name.to_string_lossy();
            let rel = path
                .strip_prefix(root)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");

            if path.is_dir() {
                if SKIPPED_REL_DIRS.contains(&rel.as_str())
                    || SKIPPED_ANY_DEPTH_DIRS.contains(&name.as_ref())
                {
                    continue;
                }
                walk(root, &path, violations);
                continue;
            }

            let lower_name = name.to_ascii_lowercase();
            if FORBIDDEN_FILE_NAMES_LOWER.contains(&lower_name.as_str())
                || FORBIDDEN_FILE_SUFFIXES_LOWER
                    .iter()
                    .any(|s| lower_name.ends_with(s))
            {
                violations.push(format!("forbidden file: {rel}"));
                continue;
            }

            if rel == SELF_GUARD_FILE {
                continue;
            }

            let Ok(bytes) = fs::read(&path) else {
                continue;
            };
            let Ok(text) = std::str::from_utf8(&bytes) else {
                continue;
            };
            for (idx, line) in text.lines().enumerate() {
                if is_allowed_line(&rel, line) {
                    continue;
                }
                let lower_line = line.to_ascii_lowercase();
                for token in FORBIDDEN_TOKENS_LOWER {
                    if lower_line.contains(token) {
                        violations.push(format!("{rel}:{}: contains `{token}`", idx + 1));
                    }
                }
            }
        }
    }

    let mut violations = Vec::new();
    walk(root, root, &mut violations);
    violations
}

#[test]
fn repo_guard_forbids_native_yaml_files_and_references() {
    let root = repo_root();
    let violations = scan_repo_for_legacy_yaml(&root);

    assert!(
        violations.is_empty(),
        "found reintroduced legacy native YAML files or references:\n{}",
        violations.join("\n")
    );
}

#[test]
fn guard_catches_yml_case_variants_nested_dist_and_unlisted_registry_lines() {
    let tmp = std::env::temp_dir().join(format!("ontographia-guard-test-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).unwrap();

    let write = |rel: &str, content: &str| {
        let full = tmp.join(rel);
        if let Some(parent) = full.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(full, content).unwrap();
    };

    // Forbidden file suffix (.native.yml and uppercase variant).
    write("examples/foo.native.yml", "classes: []\n");
    write("examples/BAR.NATIVE.YML", "classes: []\n");

    // Token native-yaml and mixed-case variants.
    write("docs/a.md", "Use native-yaml here\n");
    write("docs/b.md", "Legacy NATIVE-YAML format\n");
    write("docs/c.md", "Legacy Native_Yaml format\n");

    // Nested dist/build/site below repo root must NOT be skipped.
    write("pkg/dist/leak.txt", "native-yaml\n");
    write("pkg/build/leak.txt", "native-yaml\n");
    write("pkg/site/leak.txt", "native-yaml\n");

    // Real build outputs ARE skipped.
    write("bindings/typescript/dist/bundle.js", "native-yaml\n");
    write("bindings/wasm/dist/bundle.js", "native-yaml\n");
    write("dist/root_bundle.js", "native-yaml\n");

    // registry.rs: allowlisted error line passes, unlisted reference fails.
    write(
        "crates/ontographia-adapters/src/registry.rs",
        concat!(
            "    \"the custom native YAML ontology format (`.native.yaml`, `.ontographia.yaml`, `.ont.yaml`, \\\n",
            "    // accidental native_yaml regression\n",
        ),
    );

    // track_b_schema_convert.json: historical ontology_path passes, unlisted token fails.
    write(
        "examples/llm/eval/baselines/track_b_schema_convert.json",
        concat!(
            "        \"ontology_path\": \"/tmp/demo.native.yaml\",\n",
            "        \"note\": \"reintroduced native-yaml\"\n",
        ),
    );

    let violations = scan_repo_for_legacy_yaml(&tmp);
    let _ = fs::remove_dir_all(&tmp);

    let has = |needle: &str| violations.iter().any(|v| v.contains(needle));
    assert!(
        has("forbidden file: examples/foo.native.yml"),
        "{violations:?}"
    );
    assert!(
        has("forbidden file: examples/BAR.NATIVE.YML"),
        "{violations:?}"
    );
    assert!(has("docs/a.md:1: contains `native-yaml`"), "{violations:?}");
    assert!(has("docs/b.md:1: contains `native-yaml`"), "{violations:?}");
    assert!(has("docs/c.md:1: contains `native_yaml`"), "{violations:?}");
    assert!(
        has("pkg/dist/leak.txt:1: contains `native-yaml`"),
        "{violations:?}"
    );
    assert!(
        has("pkg/build/leak.txt:1: contains `native-yaml`"),
        "{violations:?}"
    );
    assert!(
        has("pkg/site/leak.txt:1: contains `native-yaml`"),
        "{violations:?}"
    );
    assert!(
        has("crates/ontographia-adapters/src/registry.rs:2: contains `native_yaml`"),
        "{violations:?}"
    );
    assert!(
        !has("crates/ontographia-adapters/src/registry.rs:1:"),
        "allowlisted registry.rs error line must not trigger: {violations:?}"
    );
    assert!(
        has("examples/llm/eval/baselines/track_b_schema_convert.json:2: contains `native-yaml`"),
        "{violations:?}"
    );
    assert!(
        !has("examples/llm/eval/baselines/track_b_schema_convert.json:1:"),
        "historical ontology_path line must not trigger: {violations:?}"
    );
    assert!(
        !has("bindings/typescript/dist/bundle.js")
            && !has("bindings/wasm/dist/bundle.js")
            && !has("dist/root_bundle.js"),
        "real build outputs should remain skipped: {violations:?}"
    );
}
