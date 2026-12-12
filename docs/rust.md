# Rust

The Rust workspace owns the full pipeline: ontology adapters, COM, Intent validation, QueryAst, and Cypher emitters. Language bindings are thin wrappers around `Engine::build()`.

## Crates

| Crate | Role |
|-------|------|
| `ontographia-adapters` | Format detection, `OntologyAdapter`, `load_ontology_from_path` |
| `ontographia-core` | COM, Intent, validation, AST, emitters, `Engine` |
| `ontographia-schema` | COM → Neo4j graph schema, constraint DDL, catalog diff |
| `ontographia-ffi` | Stable C ABI for Go, TypeScript, and other FFI callers |
| `ontographia-cli` | `build`, `schema`, and read-only Neo4j `execute`. Binary name `otg`. Release archives also include a copy named `ontographia` for the current tap formula |

## Quickstart (released)

Install from [crates.io](https://crates.io):

```bash
cargo add ontographia-core ontographia-adapters
# optional: schema tooling
cargo add ontographia-schema
# CLI
cargo install ontographia-cli
```

Or via Homebrew: `brew tap edgesentry/tap` then `brew install ontographia` ([tap](https://github.com/edgesentry/homebrew-tap) `Formula/ontographia.rb`). That formula installs this Rust binary. The command name is `otg` (published formula: v0.1.8 archives, `build` and `schema`). This tree's binary also runs read-only `execute` when Neo4j is available; the tap picks that up after the next release. Packaging: [`otg`](otg.md).

## Library usage

Examples below use paths under `examples/` from a [git clone](https://github.com/edgesentry/ontographia) (no build required for the released crates).

```rust
use ontographia_adapters::load_ontology_from_path;
use ontographia_core::emit::Dialect;
use ontographia_core::engine::Engine;
use ontographia_core::intent::Intent;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let ontology = load_ontology_from_path("examples/manufacturing.native.yaml")?;
    let engine = Engine::new(ontology);

    // Optional: JSON Schema for LLM / tool constrained decoding
    let _schema = engine.intent_json_schema();

    let intent: Intent = serde_json::from_str(include_str!("../examples/sample_intent.json"))?;
    let emitted = engine.build(intent, Dialect::Cypher25)?;

    println!("{}", emitted.query);
    println!("{:?}", emitted.params);
    Ok(())
}
```

`Engine::build()` runs `validate_intent` → `build_ast` → `emit_query`. Same ontology + Intent + dialect always yields the same `{ query, params }`.

## CLI

```bash
# Build Cypher from ontology + Intent JSON file
otg build \
  --ontology examples/manufacturing.native.yaml \
  --intent examples/sample_intent.json \
  --json

# Emit Neo4j schema artifacts (constraints, schema.json)
otg schema examples/manufacturing.native.yaml --json-out schema.json
otg schema examples/manufacturing.native.yaml \
  --snapshot examples/neo4j/catalog.snapshot.json
```

The samples use `otg`, the binary name on the published tap and on crates.io (`ontographia-cli` 0.1.8). `default-run` is `otg`:

```bash
cargo run -p ontographia-cli --bin otg -- build \
  --ontology examples/manufacturing.native.yaml \
  --intent examples/sample_intent.json \
  --json
```

Read-only `execute` is a subcommand of this binary. It compiles Intent JSON and, when Neo4j is reachable, runs that Cypher in Bolt read mode. Connection settings are `NEO4J_URI`, `NEO4J_USERNAME` or `NEO4J_USER`, and `NEO4J_PASSWORD`, or `--neo4j-uri`, `--neo4j-user`, `--neo4j-password`, and optional `--neo4j-database`. The Python `otg` entry point (`ontographia[cli]`) still does the same job for pip and uvx. Flags, hop limits, and the write deny list: [`otg`](otg.md).

## Next steps

- Full pipeline design: [Architecture](architecture.md)
- Run against Neo4j with seed data: [Neo4j walkthrough](end-to-end-neo4j.md)

## Developing from source (contributors)

From a git checkout:

```bash
cargo test --workspace
cargo build -p ontographia-cli --release
cargo run -p ontographia-adapters --example intent_to_cypher -- examples/manufacturing.native.yaml
bash scripts/cli_smoke_test.sh
```

Deeper checks, run locally and kept out of the pull-request gate:

```bash
bash scripts/miri.sh     # undefined-behaviour check (needs: rustup +nightly component add miri)
bash scripts/mutants.sh  # mutation testing of ontographia-core (needs: cargo install cargo-mutants --locked)
```

## Schema tooling

`ontographia-schema` derives expected Neo4j labels and relationship types from COM, emits `CREATE CONSTRAINT` DDL, and diffs against an offline catalog snapshot. See [Ontology & graph alignment](ontology-graph-alignment.md).

## Code entry points

| Task | Location |
|------|----------|
| Build a query | `ontographia-core/src/engine.rs` |
| Validate Intent | `ontographia-core/src/validate.rs` |
| Emit Cypher 25 | `ontographia-core/src/emit/cypher25.rs` |
| COM types | `ontographia-core/src/com/mod.rs` |
| Load ontology | `ontographia-adapters/src/lib.rs`, `registry.rs` |
| Add a format | New module under `ontographia-adapters/src/` + `registry.rs` |
| Graph schema / constraints | `ontographia-schema/src/` (`from_com`, `emit`, `diff`) |
| E2E adapter tests | `ontographia-adapters/tests/integration.rs` |
