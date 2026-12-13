use std::fs;
use std::path::PathBuf;

use clap::Args;
use ontographia_adapters::load_ontology_from_path;
use ontographia_schema::{
    diff, diff_has_errors, emit_cypher25_constraints, emit_schema_json, GraphSchema, GraphSnapshot,
};

#[derive(Args)]
pub struct SchemaArgs {
    /// Path to the ontology file
    pub ontology: PathBuf,

    /// Write UNIQUE constraint Cypher to this file (default: stdout)
    #[arg(long)]
    pub out: Option<PathBuf>,

    /// Write schema.json to this file
    #[arg(long)]
    pub json_out: Option<PathBuf>,

    /// Compare against a catalog snapshot JSON; exit 1 on drift
    #[arg(long)]
    pub snapshot: Option<PathBuf>,
}

pub fn run(args: SchemaArgs) -> Result<(), Box<dyn std::error::Error>> {
    let ontology = load_ontology_from_path(&args.ontology)?;
    let schema = GraphSchema::from_com(&ontology);
    let cypher = emit_cypher25_constraints(&schema);
    let json = emit_schema_json(&schema)?;

    match &args.out {
        Some(path) => write_file(path, &cypher, "constraints Cypher")?,
        None => println!("{cypher}"),
    }

    if let Some(path) = &args.json_out {
        write_file(path, &json, "schema JSON")?;
    }

    if let Some(path) = args.snapshot {
        let text = fs::read_to_string(&path)?;
        let snapshot = GraphSnapshot::from_json_str(&text)?;
        let result = diff(&schema, &snapshot);
        if diff_has_errors(&result) {
            return Err(format!("schema diff errors: {result:?}").into());
        }
        eprintln!(
            "snapshot matches ontology-derived schema: {}",
            path.display()
        );
    }

    Ok(())
}

fn write_file(
    path: &PathBuf,
    contents: &str,
    label: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, contents)?;
    eprintln!("wrote {label}: {}", path.display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn example_path(name: &str) -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples")
            .join(name)
    }

    /// `otg schema` must exit 0 on every committed example format now that
    /// the registry runs the structural check for all of them (issue #186):
    /// owl.ttl, jsonld, obo and linkml included.
    #[test]
    fn schema_command_accepts_every_committed_example_format() {
        for name in [
            "manufacturing.native.yaml",
            "manufacturing.linkml.yaml",
            "manufacturing.owl.ttl",
            "manufacturing.jsonld",
            "manufacturing.obo",
        ] {
            let json_out = std::env::temp_dir().join(format!(
                "ontographia-schema-{}-{name}.json",
                std::process::id()
            ));
            let cypher_out = std::env::temp_dir().join(format!(
                "ontographia-schema-{}-{name}.cypher",
                std::process::id()
            ));
            let args = SchemaArgs {
                ontology: example_path(name),
                out: Some(cypher_out.clone()),
                json_out: Some(json_out.clone()),
                snapshot: None,
            };
            super::run(args).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert!(json_out.exists(), "{name}: schema.json must be written");
            let _ = fs::remove_file(&json_out);
            let _ = fs::remove_file(&cypher_out);
        }
    }

    /// `otg schema --json-out` includes parsed relationship properties for
    /// LinkML ontologies identically to native YAML (issue #218).
    #[test]
    fn schema_command_emits_linkml_relationship_properties() {
        let linkml_json = std::env::temp_dir().join(format!(
            "ontographia-schema-{}-link-evidence-linkml.json",
            std::process::id()
        ));
        let native_json = std::env::temp_dir().join(format!(
            "ontographia-schema-{}-link-evidence-native.json",
            std::process::id()
        ));
        let cypher_out = std::env::temp_dir().join(format!(
            "ontographia-schema-{}-link-evidence.cypher",
            std::process::id()
        ));

        super::run(SchemaArgs {
            ontology: example_path("link_evidence.linkml.yaml"),
            out: Some(cypher_out.clone()),
            json_out: Some(linkml_json.clone()),
            snapshot: None,
        })
        .unwrap();
        super::run(SchemaArgs {
            ontology: example_path("link_evidence.native.yaml"),
            out: Some(cypher_out.clone()),
            json_out: Some(native_json.clone()),
            snapshot: None,
        })
        .unwrap();

        let linkml_val: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&linkml_json).unwrap()).unwrap();
        let native_val: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&native_json).unwrap()).unwrap();

        assert_eq!(linkml_val, native_val);
        assert_eq!(
            linkml_val["relationship_types"]["uses"]["properties"]["asserting_source"],
            serde_json::json!("iri")
        );
        assert_eq!(
            linkml_val["relationship_types"]["uses"]["properties"]["retrieved_at"],
            serde_json::json!("datetime")
        );
        assert_eq!(
            linkml_val["relationship_types"]["uses"]["required_properties"],
            serde_json::json!(["asserting_source"])
        );

        let _ = fs::remove_file(&linkml_json);
        let _ = fs::remove_file(&native_json);
        let _ = fs::remove_file(&cypher_out);
    }
}
