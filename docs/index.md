# Ontographia

**Any ontology in, Cypher 25 out — deterministically.**

Ontographia normalizes domain knowledge from RDF/OWL, LinkML, SAMM, SHACL, and other open ontology formats into a **Canonical Ontology Model (COM)**, validates **Intent JSON** against that model, and builds **parameter-bound Cypher 25** queries via a GQL-aware AST.

```
Ontology → Adapter → COM → validate(Intent) → QueryAst → Emitter → CYPHER 25 + params
```

Intent JSON is produced outside the core (LLM or hand-authored), constrained by `intent_json_schema()`. Pipeline details: [Architecture](architecture.md) · [Guarantees and limits](architecture.md#guarantees-and-limits).

## Why Ontographia

- LLM-generated Cypher suffers from schema hallucination and syntax errors
- Static query templates are expensive to maintain
- Ontologies live in many open formats (W3C RDF/OWL/SHACL, LinkML, SAMM, OBO, SKOS, JSON-LD) but graph queries need a single safe pipeline

## Golden rules

1. **LLMs emit Intent JSON, not Cypher** — the core validates and emits queries.
2. **Ontology is the source of truth** for class, relationship, and property names.
3. **Filter values are always bound** as `$param_N`; user input is never concatenated into query strings.
4. **Default dialect is `cypher25`** (Neo4j 2025.06+ with `FILTER` clause).

## Install (released versions)

| Target | Install |
|--------|---------|
| CLI (Homebrew, primary) | `brew tap edgesentry/tap` then `brew install ontographia` ([tap](https://github.com/edgesentry/homebrew-tap) `Formula/ontographia.rb`, v0.1.8 archives). Rust binary; the command is `otg`. The published archive has `build` and `schema`. This tree's `otg` also runs read-only `execute` when Neo4j is available; the tap picks that up after the next CLI release. Guide: [otg](otg.md) |
| CLI (Python entry point) | `uvx --from "ontographia[cli]" otg` or `pip install "ontographia[cli]"`. Same command name on the library extra, including read-only `execute`. This is the Python install, not the Homebrew install. [otg](otg.md) |
| Rust libs | `ontographia-core`, `ontographia-adapters`, `ontographia-schema` on [crates.io](https://crates.io). `cargo install ontographia-cli` installs the CLI crate |
| Python | `pip install ontographia` (wheels for 3.11–3.13 on Linux, macOS arm64, Windows); optional Intent layer: `pip install "ontographia[llm]"` ([docs](llm.md)); optional MCP server: `pip install "ontographia[mcp]"` ([docs](mcp.md)) |
| Go | `go get github.com/edgesentry/ontographia/bindings/go@v0.1.8` (+ FFI lib from Releases). Link with `LIBRARY_PATH` / `CGO_LDFLAGS`; see [Go](go.md). The published `v0.1.8` module still hardcodes a checkout `target/release` path; this tree does not |
| TypeScript / JavaScript | `npm install @edgesentry/ontographia` (Node.js 22+). Installs one prebuilt `libontographia_ffi` (Linux x64, Linux arm64, macOS arm64, Windows x64). Published at 0.1.8, including `@edgesentry/ontographia-darwin-arm64`. User guide deferred. |
| Browser / WASM | `npm install @edgesentry/ontographia-wasm`. Same core crates compiled to `wasm32-unknown-unknown`; Intent → Cypher inside the browser, no Node addon or server. [WASM](wasm.md) |

Release process, including what to run on GitHub Actions and on a Mac before the next Release: [Pre-release checks](release.md#pre-release-checks).

```bash
otg build --ontology examples/manufacturing.linkml.yaml \
  --intent examples/sample_intent.json --json
otg schema examples/manufacturing.linkml.yaml --json-out schema.json
```

**Quickstart:** language guides ([Rust](rust.md) / [Python](python.md) / [Go](go.md) / [Browser WASM](wasm.md)) → [Neo4j walkthrough](end-to-end-neo4j.md).

## Supported ontology formats

| Format | Extensions |
|--------|------------|
| LinkML | `.linkml.yaml`, `.linkml.yml` |
| Turtle / OWL | `.ttl`, `.turtle`, `.owl` |
| SAMM Aspect Model | `.ttl` (detected by content, not by name; supported subset: `crates/ontographia-adapters/src/samm/mod.rs`) |
| JSON-LD | `.jsonld` |
| SHACL | `.shacl.ttl` |
| SKOS | `.skos.ttl` |
| OBO | `.obo` |

Detection and routing: `crates/ontographia-adapters/src/registry.rs`.

## Dialects

- **`cypher25`** (default) — Neo4j Cypher 25 with `CYPHER 25` prefix and `FILTER` clause
- **`cypher5`** — legacy fallback with `WHERE`
- **`gql`** — GQL-oriented prototype emitter

## Documentation map

| Topic | Page |
|-------|------|
| Quickstart (install → Neo4j demo) | [Rust](rust.md) / [Python](python.md) / [Go](go.md) → [Neo4j walkthrough](end-to-end-neo4j.md) |
| Rust library & CLI | [Rust](rust.md) |
| `otg` CLI and packaging | [otg CLI](otg.md) |
| Python bindings (PyO3) | [Python](python.md) |
| Go bindings (cgo / FFI) | [Go](go.md) |
| TypeScript / JavaScript bindings | `bindings/typescript` (registry upload is the Release workflow only; user guide deferred) |
| Browser WASM (`@edgesentry/ontographia-wasm`) | [WASM](wasm.md) |
| Pipeline, COM, validation, emitters | [Architecture](architecture.md) |
| Related Text2Cypher / adaptive-decoding work | [Related work](related-work.md) |
| Intent layer (`ontographia[llm]`, experimental) | [Intent layer (LLM)](llm.md) |
| MCP server (`ontographia[mcp]`, experimental) | [MCP server](mcp.md) |
| Intent-layer evaluation (Track A baselines) | [Evaluation](evaluation.md) |
| Neo4j seed data + execute queries | [Neo4j walkthrough](end-to-end-neo4j.md) |
| Ontology ↔ Neo4j schema alignment | [Ontology & graph alignment](ontology-graph-alignment.md) |
| Local LLM via LiteLLM proxy | [LiteLLM (local)](litellm-local.md) |
| Release tagging, pre-release checks, CI artifacts | [Release](release.md#pre-release-checks) |
| Repository directories | [Repository layout](repository-layout.md) |

## License

Apache-2.0
