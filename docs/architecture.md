# Architecture

Ontographia separates **what the graph schema allows** (ontology) from **what the user wants to find** (Intent JSON). The Rust core owns parsing, validation, AST construction, and emission. Language bindings are thin wrappers; LLM / agent layers sit outside the core and must never emit raw Cypher.

## End-to-end pipeline

```mermaid
flowchart LR
  subgraph ingest ["Ingest (adapters)"]
    O["Ontology file\n(TTL, YAML, …)"]
    A["OntologyAdapter"]
    COM["CanonicalOntology (COM)"]
    O --> A --> COM
  end

  subgraph llm ["App / agent layer (out of core)"]
    S["intent_json_schema()"]
    L["LLM or hand-authored Intent JSON"]
    COM --> S --> L
  end

  subgraph core ["ontographia-core"]
    V["validate_intent()"]
    B["build_ast()"]
    AST["QueryAst"]
    E["Emitter (cypher25 / cypher5 / gql)"]
    L --> V --> B --> AST --> E
  end

  E --> OUT["{ query, params }"]
```

At runtime the public entry point is `Engine::build()`:

```rust
pub fn build(&self, intent: Intent, dialect: Dialect) -> Result<EmittedQuery> {
    let validated = validate_intent(&self.ontology, intent)?;
    let ast = build_ast(&self.ontology, &validated)?;
    emit_query(dialect, &ast, validated.params())
}
```

Source: [`crates/ontographia-core/src/engine.rs`](https://github.com/edgesentry/ontographia/blob/main/crates/ontographia-core/src/engine.rs)

## Design principles

| Principle | Implication |
|-----------|-------------|
| **Ontology is source of truth** | Valid `class`, `relationship`, and `property` names come only from COM after adapter parsing. |
| **LLMs emit Intent, not Cypher** | Schema-constrained JSON is validated before any query text is produced. |
| **Parameter binding** | Filter literals are extracted into `params` (`param_0`, `param_1`, …) and referenced as `$param_N` in emitted Cypher. |
| **Determinism** | Same ontology + Intent + dialect → same `{ query, params }`. |
| **Single implementation** | Extend `ontographia-core` / `ontographia-adapters`; do not duplicate logic in bindings. |

## Guarantees and limits

Ontographia's safety claim holds within a defined boundary. For how ontology conformance relates to a live Neo4j database (L1–L5), see [Ontology & graph alignment](ontology-graph-alignment.md).

### Guaranteed when an Intent is accepted

When [`validate_intent()`](https://github.com/edgesentry/ontographia/blob/main/crates/ontographia-core/src/validate.rs) returns a `ValidatedIntent` (its fields are private, so callers outside the validator cannot construct or mutate one directly):

- **COM membership (L1)** — every node `class`, traversal `relationship`, and projected or filtered `property` exists in the loaded `CanonicalOntology` (COM), with class inheritance resolved where applicable.
- **Traversal domain/range (L5, Intent validation only)** — each `traverse` step's `from_class` / `to_class` aligns with the resolved node classes (subclass-aware).
- **Safe identifiers and bound parameters** — Intent-supplied identifiers (`alias`, `as_name`, `order_by.alias`) are checked with `is_safe_cypher_ident` (`^[A-Za-z_][A-Za-z0-9_]*$`), and [`render_ident`](https://github.com/edgesentry/ontographia/blob/main/crates/ontographia-core/src/emit/cypher25.rs) backtick-quotes any identifier outside that grammar. Filter literal values are stored in `ValidatedIntent::params()` as `param_0`, `param_1`, … and emitted as `$param_N` placeholders rather than embedded in query text.
- **Deterministic output** — the same `CanonicalOntology`, `Intent`, and `Dialect` always produce the same `EmittedQuery { query, params }`.

### Trusted base

These guarantees assume the following components are correct:

- **Ontology source and adapter** — the input ontology file and the [`OntologyAdapter`](https://github.com/edgesentry/ontographia/blob/main/crates/ontographia-adapters/src/registry.rs) that parsed it into COM.
- **Rust core** — [`validate.rs`](https://github.com/edgesentry/ontographia/blob/main/crates/ontographia-core/src/validate.rs) (`ValidatedIntent` and `build_ast`), [`engine.rs`](https://github.com/edgesentry/ontographia/blob/main/crates/ontographia-core/src/engine.rs), and the [emitters](https://github.com/edgesentry/ontographia/tree/main/crates/ontographia-core/src/emit/).
- **FFI and WASM ABI callers** — callers of [`ontographia-ffi`](https://github.com/edgesentry/ontographia/blob/main/crates/ontographia-ffi/src/lib.rs) and the [browser WASM module](https://github.com/edgesentry/ontographia/blob/main/examples/plm/browser-spike/wasm/src/lib.rs) must uphold the documented pointer, UTF-8, and `otg_free_*` contracts (`unsafe` blocks carry `SAFETY` comments and are checked locally with `scripts/miri.sh`, outside the PR CI gate).
- **Execution environment (`execute`)** — for `otg execute` and the [MCP server](mcp.md), the Neo4j catalog, constraints, and data alignment (L2–L4 in [ontology-graph-alignment.md](ontology-graph-alignment.md)), plus the read-only execution guards (single-hop policy, write-clause deny list, and Neo4j read-only transaction mode).

### Not guaranteed

- **Semantic match to the user's question** — Ontographia does not verify that the Intent asks what the user meant (e.g., wrong class, wrong filter value, or missing condition). Intent accuracy is the LLM or caller's responsibility, tracked by Hit rate and Exec Match in [Evaluation](evaluation.md).
- **Non-empty or correct Neo4j rows (L2–L4)** — a valid query can return zero rows or stale results if Neo4j lacks matching labels, relationship types, unique constraints, or data; see [ontology-graph-alignment.md](ontology-graph-alignment.md).
- **Ontology correctness or entailment** — Ontographia does not check whether the ontology models the domain accurately, and adapters extract asserted schema only (no RDF/OWL reasoning).
- **Database-level L5 enforcement or `gql` readiness** — Neo4j does not natively enforce COM `from_class` / `to_class` rules on writes, and the `gql` dialect emitter is a prototype.

## Crate layout

| Crate | Responsibility |
|-------|----------------|
| [`ontographia-adapters`](https://github.com/edgesentry/ontographia/tree/main/crates/ontographia-adapters/) | Format detection, `OntologyAdapter` implementations, `load_ontology()` |
| [`ontographia-core`](https://github.com/edgesentry/ontographia/tree/main/crates/ontographia-core/) | COM, Intent types, validation, QueryAst, emitters, `Engine` |
| [`ontographia-schema`](https://github.com/edgesentry/ontographia/tree/main/crates/ontographia-schema/) | COM → expected Neo4j graph schema, constraint DDL, offline catalog diff |
| [`ontographia-ffi`](https://github.com/edgesentry/ontographia/tree/main/crates/ontographia-ffi/) | Stable C ABI for non-Rust callers |
| [`bindings/python`](https://github.com/edgesentry/ontographia/tree/main/bindings/python/) | PyO3 wrapper around `Engine` |
| [`bindings/go`](https://github.com/edgesentry/ontographia/tree/main/bindings/go/) | cgo wrapper over `ontographia-ffi` |
| [`bindings/typescript`](https://github.com/edgesentry/ontographia/tree/main/bindings/typescript/) | Node wrapper over `ontographia-ffi` (koffi) |

## Stage 1 — Ontology ingestion

### Adapter registry

`AdapterRegistry::load()` probes adapters in a fixed order (LinkML → OBO → JSON-LD → SAMM → Turtle/OWL → SHACL → SKOS) using `detect()` heuristics on bytes and optional path hints. The SAMM probe is content based (the SAMM meta-model namespace), so a SAMM Aspect Model `.ttl` never falls through to the Turtle/OWL mapping.

Each adapter implements:

```rust
pub trait OntologyAdapter {
    fn name(&self) -> &'static str;
    fn detect(source: &[u8], path_hint: Option<&str>) -> bool;
    fn parse(source: &[u8]) -> Result<CanonicalOntology>
    where
        Self: Sized;
    fn supported_extensions() -> &'static [&'static str];
}
```

Source: [`crates/ontographia-adapters/src/registry.rs`](https://github.com/edgesentry/ontographia/blob/main/crates/ontographia-adapters/src/registry.rs)

Adapters **must** map their source format into COM. There is no alternate internal representation.

### Canonical Ontology Model (COM)

COM is the shared intermediate representation for all formats. JSON Schema: [`schemas/com.schema.json`](https://github.com/edgesentry/ontographia/blob/main/schemas/com.schema.json).

| COM section | Purpose |
|-------------|---------|
| `classes` | Node labels, optional IRI, `super_classes` for inheritance |
| `relationships` | Edge types with optional `from_class` / `to_class` domain/range and per-relationship `properties` (LinkML `annotations.relationship_properties`) |
| `properties` | Datatype properties per owner class |
| `constraints` | SHACL-style hints (min/max count, pattern, …) |
| `namespaces` | Prefix → IRI map from source ontology |
| `source` | Provenance (`format`, `uri`, `version`) |

`CanonicalOntology` exposes resolution helpers used during validation: `resolve_class`, `resolve_relationship`, `resolve_property` (with inheritance via `ancestor_classes`), `resolve_relationship_property`, and `is_subclass_of`.

## Stage 2 — Intent JSON schema (LLM boundary)

`Engine::intent_json_schema()` generates a JSON Schema for the `Intent` struct and **injects ontology-specific enums** for `class` and `relationship` fields so constrained decoding / tool schemas cannot invent schema names.

```rust
pub fn intent_json_schema(ontology: &CanonicalOntology) -> serde_json::Value {
    let mut schema = serde_json::to_value(schemars::schema_for!(crate::intent::Intent))
        .expect("schema serialization");
    enrich_with_ontology(&mut schema, ontology);
    schema
}
```

Source: [`crates/ontographia-core/src/schema_gen.rs`](https://github.com/edgesentry/ontographia/blob/main/crates/ontographia-core/src/schema_gen.rs)

Intent extraction (LLM prompts, retries, repair) lives in the **application layer** — the optional Python extra [`ontographia[llm]`](llm.md), [skills/ontographia-cypher-builder/SKILL.md](https://github.com/edgesentry/ontographia/blob/main/skills/ontographia-cypher-builder/SKILL.md), thin demos under [`examples/llm/`](https://github.com/edgesentry/ontographia/tree/main/examples/llm/), and [Neo4j walkthrough](end-to-end-neo4j.md). The core only defines the shape and validates instances.

### Intent structure

| Field | Role |
|-------|------|
| `start` | `{ class, alias }` — anchor node of the pattern |
| `traverse` | Ordered relationship hops (`relationship`, `direction`, `to`, optional `from` (branch origin, see below), optional `min_hops` / `max_hops`, optional `alias` binding the relationship variable for its properties — single-hop steps only, not inside `not_exists`). Read-only execute allows only one hop: both bounds omitted, or both exactly `1`, including every step inside `not_exists[].traverse`. See [MCP server](mcp.md). |
| `filter` | Property predicates on bound aliases |
| `not_exists` | Correlated `NOT EXISTS { MATCH … }` sub-patterns (anti-join), joined with `AND` |
| `return` | Projections (property, whole node, or aggregate) |
| `order_by`, `limit`, `skip` | Result shaping |
| `optional` | When true, `OPTIONAL MATCH` instead of `MATCH` |
| `distinct` | Optional boolean (default `false`); when true, emits `RETURN DISTINCT` to deduplicate projected rows |

### Branching traversals (`traverse[].from`)

A step continues from the previous step's `to` (or from `start` for the first step) unless it sets `from`. `from` names a node alias that is already bound: `start.alias` or the `to.alias` of an earlier step. A step whose `from` is not the end of the current chain starts a new comma-separated pattern, so sibling relationships of one node can be bound in one Intent:

```json
{
  "start": { "class": "QuantityDifference", "alias": "d" },
  "traverse": [
    { "relationship": "COMPARES_PART", "direction": "out", "to": { "class": "Part", "alias": "part" } },
    { "relationship": "COMPARED_IN", "direction": "out", "from": "d", "to": { "class": "Container", "alias": "container" } },
    { "relationship": "FOR_VARIANT", "direction": "out", "from": "d", "to": { "class": "Version", "alias": "version" } }
  ],
  "return": [
    { "alias": "part", "property": "part_number", "as_name": "part_number" },
    { "alias": "container", "property": "container_code", "as_name": "container_code" },
    { "alias": "version", "property": "version_code", "as_name": "version_code" }
  ]
}
```

```cypher
MATCH (d:QuantityDifference)-[:COMPARES_PART]->(part:Part), (d)-[:COMPARED_IN]->(container:Container), (d)-[:FOR_VARIANT]->(version:Version)
RETURN part.part_number AS part_number, container.container_code AS container_code, version.version_code AS version_code
```

An Intent without `from` compiles to the same single chain as before. `from` is not supported inside `not_exists`.

Types: [`crates/ontographia-core/src/intent.rs`](https://github.com/edgesentry/ontographia/blob/main/crates/ontographia-core/src/intent.rs)

### Correlated `not_exists`

Each `not_exists` entry is a sub-pattern with the same shape as the main pattern
(`start`, `traverse`, optional `filter`). It compiles to an anti-join:

```json
{
  "start": { "class": "Part", "alias": "part" },
  "filter": [{ "alias": "part", "property": "category_slug", "op": "eq", "value": "fasteners-and-hardware" }],
  "not_exists": [
    {
      "start": { "class": "Usage", "alias": "u" },
      "traverse": [
        { "relationship": "USES_ITEM", "direction": "out", "to": { "class": "Part", "alias": "part" } }
      ],
      "filter": [{ "alias": "u", "property": "match_method", "op": "eq", "value": "exact" }]
    }
  ],
  "return": [{ "alias": "part", "property": "name", "as_name": "part" }],
  "limit": 200
}
```

```cypher
CYPHER 25
MATCH (part:Part)
FILTER part.category_slug = $param_0 AND NOT EXISTS { MATCH (u:Usage)-[:USES_ITEM]->(part) FILTER u.match_method = $param_1 }
RETURN part.name AS part
LIMIT 200
```

Rules:

- **Correlation.** Every entry must reuse at least one alias already bound in the main pattern. The correlated node is emitted as a bare variable (`(part)`), without a label, and its declared class must equal the class bound in the main pattern. An entry with no correlated alias is rejected.
- **New aliases.** Every other alias is new and unique across the whole Intent (main pattern and all entries). An alias may not appear twice inside one entry.
- **At least one step.** An entry that is only the correlated node is rejected; each entry needs at least one `traverse` step.
- **Own filters only.** A sub-pattern `filter` may refer only to that entry's aliases (new or correlated). Sub-pattern-only aliases cannot appear in `return`, `order_by`, or the main `filter`.
- **Ontology checks.** Classes, relationships, relationship origin/target, and properties are validated exactly like the main pattern.
- **Parameters.** Main filter values are `param_0..param_{n-1}`; sub-pattern filter values follow in Intent order (entry 0's filters, then entry 1's, …), continuing the same counter. Values are never interpolated.
- **Dialects.** Cypher 25 emits `FILTER … NOT EXISTS { MATCH … FILTER … }`; Cypher 5 rewrites both levels to `WHERE … NOT EXISTS { MATCH … WHERE … }`; GQL keeps the Cypher 25 body.
- **Combination.** `not_exists` with `optional: true` is rejected. Positive `EXISTS`, `COUNT` subqueries, `OR` between entries, and nested sub-patterns are not supported.

## Stage 3 — Validation

`validate_intent()` checks Intent against COM **before** AST construction:

1. **Classes** — `start.class` and each `traverse.to.class` must exist in COM.
2. **Relationships** — each `traverse.relationship` must exist; `from_class` / `to_class` must align with the step's origin node (subclass-aware, direction-aware). The origin is the class of the `from` alias when set, otherwise of the previous step's `to` (or `start`).
3. **Aliases** — unique across the pattern, including relationship variables (`traverse[].alias`, which share the node-alias namespace); filter/return aliases must refer to the pattern. `traverse[].from` must name `start.alias` or an earlier `traverse[].to.alias` (not a relationship alias, not a later step). A relationship alias needs a single-hop step and is rejected inside `not_exists`.
4. **Properties** — filter and return properties must exist on the resolved class (inheritance-aware), or — on a relationship alias — on that step's relationship.
5. **Return** — at least one `return` item required; a relationship alias must project one of its properties, never the relationship itself.
6. **`not_exists`** — each entry is validated as a correlated sub-pattern: at least one main alias reused with the same class, new aliases unique across the Intent, at least one traverse step, relationship origin/target checks, and filters restricted to that entry's aliases. See [Correlated `not_exists`](#correlated-not_exists).

On success, filter literal values are copied into the bound parameters of `ValidatedIntent` (read with `params()`) as `param_0`, `param_1`, … (main filters first, then `not_exists` filters in Intent order) — never embedded in query strings.

Implementation: [`crates/ontographia-core/src/validate.rs`](https://github.com/edgesentry/ontographia/blob/main/crates/ontographia-core/src/validate.rs)

## Stage 4 — QueryAst

`build_ast()` maps validated Intent to a dialect-neutral `QueryAst`:

- `MatchClause` — linear node/relationship chain (one `PatternNode` today)
- `FilterNode` — references `$param_N` by name, not inline values
- `SubPatternNode` — a `PatternNode` plus filters for one `not_exists` entry; the correlated node carries no labels
- `ReturnNode` — property, node, or aggregate expressions
- `order_by`, `limit`, `skip`

The AST is intentionally close to Cypher/GQL structure but **not** a string template. Emitters own syntax details (`FILTER` vs `WHERE`, `CYPHER 25` prefix, etc.).

Types: [`crates/ontographia-core/src/ast/mod.rs`](https://github.com/edgesentry/ontographia/blob/main/crates/ontographia-core/src/ast/mod.rs)

## Stage 5 — Emission

`emit_query(dialect, ast, params)` dispatches to a `QueryEmitter` implementation:

| Dialect | Emitter | Notes |
|---------|---------|-------|
| `cypher25` (default) | `Cypher25Emitter` | `CYPHER 25` prefix, `FILTER` clause — Neo4j 2025.06+; `not_exists` renders inline as `NOT EXISTS { MATCH … FILTER … }` |
| `cypher5` | `Cypher5Emitter` | Legacy `WHERE` for older Neo4j (including the inner `not_exists` clause) |
| `gql` | `GqlEmitter` | GQL-oriented prototype (keeps the Cypher 25 body) |

Output is always `EmittedQuery { query, params }`. Filter values appear only in `params`; the query string contains `$param_N` placeholders.

Implementation: [`crates/ontographia-core/src/emit/`](https://github.com/edgesentry/ontographia/tree/main/crates/ontographia-core/src/emit/)

## Bindings

Bindings call the same `Engine` API; they do not fork validation or emission. Usage guides:

- [Rust](rust.md) — direct `Engine` API and CLI
- [Python](python.md) — PyO3 `Engine.load()` / `build()`
- [Go](go.md) — C FFI via `ontographia-ffi`
- TypeScript / JavaScript — `bindings/typescript` (koffi over `ontographia-ffi`; user guide deferred)

## Graph schema governance (`ontographia-schema`)

Ontographia **core** validates Intent against COM; it does **not** verify that a live Neo4j database matches the ontology. That boundary is handled by [`ontographia-schema`](https://github.com/edgesentry/ontographia/tree/main/crates/ontographia-schema/):

```
COM → GraphSchema::from_com()
         ├─ emit_cypher25_constraints()  → CREATE CONSTRAINT DDL
         └─ diff(schema, GraphSnapshot)  → missing/extra labels & rel types
```

| API | Purpose |
|-----|---------|
| `GraphSchema::from_com` | Derive expected node labels, relationship types, and `unique` properties from COM |
| `emit_cypher25_constraints` | Generate `CREATE CONSTRAINT … IF NOT EXISTS` for properties marked `unique: true` in the ontology |
| `GraphSnapshot` | Offline JSON catalog (`labels`, `relationship_types`) — e.g. [`examples/neo4j/catalog.snapshot.json`](https://github.com/edgesentry/ontographia/blob/main/examples/neo4j/catalog.snapshot.json) |
| `diff` | Report schema drift between COM-derived expectations and a snapshot |

CLI example:

```bash
otg schema examples/manufacturing.linkml.yaml
otg schema examples/manufacturing.linkml.yaml --snapshot examples/neo4j/catalog.snapshot.json
```

**Out of scope (v1):** Neo4j live introspection, data seed generation, automatic migration execution. Seed data remains in [`examples/neo4j/seed.cypher`](https://github.com/edgesentry/ontographia/blob/main/examples/neo4j/seed.cypher); generated constraints are tested for semantic equivalence.

Mark business-key properties with `identifier: true` (or `key: true`) in LinkML YAML (see [`examples/manufacturing.linkml.yaml`](https://github.com/edgesentry/ontographia/blob/main/examples/manufacturing.linkml.yaml)).

**Roles and guarantees (ontology ↔ Neo4j ↔ executable queries):** [ontology-graph-alignment.md](ontology-graph-alignment.md)

## What is intentionally outside the core

The core must stay **LLM-agnostic and driver-agnostic**: same `Engine::build` for hand-authored Intent, mock fixtures, and live models. Prompt shaping, schema subsetting, execution feedback, and Neo4j sessions are **agent / app concerns** — they may call `intent_json_schema()` / `build()`, but they must not live inside emitters or validation. That keeps bindings thin, lets apps swap LLM backends, and ensures Cypher always comes from deterministic compilation (never from an LLM rewrite). Packaged helpers: [`ontographia[llm]`](llm.md); thin demos: [`examples/llm/`](https://github.com/edgesentry/ontographia/tree/main/examples/llm/).

| Concern | Where it lives |
|---------|----------------|
| LLM API calls / Intent extraction | Optional Python extra [`ontographia.llm`](llm.md) (`pip install "ontographia[llm]"`), agent skills |
| Ontology subset for Intent prompts | `ontographia.llm.subset` ([issue #45](https://github.com/edgesentry/ontographia/issues/45)) |
| Neo4j driver / execution | Rust `otg execute` (`crates/ontographia-cli`, read-only), `examples/run_neo4j_demo.py`, `run_llm_e2e.py`, user applications (not part of the `llm` extra, and not inside `Engine::build`) |
| Execution → Intent refinement | `ontographia.llm` + `--refine-on-exec` ([issue #46](https://github.com/edgesentry/ontographia/issues/46)) |
| Intent-layer evaluation harnesses | [`examples/llm/eval/`](https://github.com/edgesentry/ontographia/tree/main/examples/llm/eval/) — [evaluation.md](evaluation.md) |
| RDF reasoning / OWL entailment | Out of scope — adapters extract asserted schema only |
| Ontology ↔ Neo4j catalog alignment | [`ontographia-schema`](https://github.com/edgesentry/ontographia/tree/main/crates/ontographia-schema/) (offline diff + constraint DDL) |
| Graph data seeding | [`examples/neo4j/seed.cypher`](https://github.com/edgesentry/ontographia/blob/main/examples/neo4j/seed.cypher) |

## Extension points

| Change | Steps |
|--------|-------|
| **New ontology format** | Implement `OntologyAdapter` → map to COM → register in `registry.rs` → add example + integration test |
| **New Intent capability** | Extend `Intent` + validation + `build_ast` + **all** emitters |
| **New dialect** | Add `QueryEmitter` + `Dialect` variant |
| **New language binding** | Prefer `ontographia-ffi` C ABI or direct Rust crate dependency |
| **Graph schema / constraints** | Extend `ontographia-schema` (`from_com`, `emit`, `diff`) |

## Related docs

- Related work (Text2Cypher / adaptive decoding): [related-work.md](related-work.md)
- Evaluation baselines (Track A): [evaluation.md](evaluation.md)
- Neo4j walkthrough: [end-to-end-neo4j.md](end-to-end-neo4j.md)
- Ontology ↔ graph alignment: [ontology-graph-alignment.md](ontology-graph-alignment.md)
- Agent routing: [AGENTS.md](https://github.com/edgesentry/ontographia/blob/main/AGENTS.md)
- COM JSON Schema: [repository-layout.md](repository-layout.md#schemas)
