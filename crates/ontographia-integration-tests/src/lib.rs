//! Embedded Relate loading and read-only execution helpers for offline tests.
//!
//! Relate (`relate` crate, Apache-2.0, https://github.com/relatedb/relate) is
//! external OSS by Neo4j.

use std::collections::BTreeMap;
use std::fs::File;
use std::path::Path;

use parquet::file::reader::{FileReader, SerializedFileReader};
use parquet::record::Field;
use relate::{
    binding_error_metadata, error_info, params_from_value, AccessMode, Connection, Database, Error,
    Value,
};
use serde::Deserialize;

const TEMP_ID_PROP: &str = "__eval_node_id";

#[derive(Debug, Deserialize)]
struct JsonGraph {
    nodes: Vec<JsonNode>,
    edges: Vec<JsonEdge>,
}

#[derive(Debug, Deserialize)]
struct JsonNode {
    id: String,
    #[serde(default)]
    label: String,
    #[serde(default)]
    labels: Vec<String>,
    #[serde(default)]
    properties: BTreeMap<String, serde_json::Value>,
}

#[derive(Debug, Deserialize)]
struct JsonEdge {
    from: String,
    to: String,
    #[serde(rename = "type")]
    rel_type: String,
    #[serde(default)]
    properties: BTreeMap<String, serde_json::Value>,
}

fn cypher_ident(raw: &str) -> String {
    let escaped = raw.replace('`', "``");
    format!("`{escaped}`")
}

fn json_to_relate_value(value: &serde_json::Value) -> Result<Value, String> {
    match value {
        serde_json::Value::Null => Ok(Value::Null),
        serde_json::Value::Bool(b) => Ok(Value::Bool(*b)),
        serde_json::Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                Ok(Value::Int(i))
            } else if let Some(f) = n.as_f64() {
                if f.is_finite() {
                    Ok(Value::Float(f))
                } else {
                    Err(format!("non-finite float in graph property: {n}"))
                }
            } else {
                Err(format!("unsupported number in graph property: {n}"))
            }
        }
        serde_json::Value::String(s) => Ok(Value::String(s.as_str().into())),
        serde_json::Value::Array(items) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                out.push(json_to_relate_value(item)?);
            }
            Ok(Value::List(out.into()))
        }
        serde_json::Value::Object(map) => {
            let mut out = BTreeMap::new();
            for (k, v) in map {
                out.insert(k.clone(), json_to_relate_value(v)?);
            }
            Ok(Value::Map(out.into()))
        }
    }
}

fn relate_value_to_json(value: &Value) -> serde_json::Value {
    match value {
        Value::Null => serde_json::Value::Null,
        Value::Bool(b) => serde_json::Value::Bool(*b),
        Value::Int(i) => serde_json::Value::Number((*i).into()),
        Value::Float(f) => serde_json::Number::from_f64(*f)
            .map_or(serde_json::Value::Null, serde_json::Value::Number),
        Value::String(s) => serde_json::Value::String(s.to_string()),
        Value::List(items) => {
            serde_json::Value::Array(items.iter().map(relate_value_to_json).collect())
        }
        Value::Map(map) => {
            let mut obj = serde_json::Map::new();
            for (k, v) in map.iter() {
                obj.insert(k.clone(), relate_value_to_json(v));
            }
            serde_json::Value::Object(obj)
        }
        other => serde_json::Value::String(other.to_string()),
    }
}

fn parquet_field_to_relate_value(field: &Field) -> Option<Value> {
    match field {
        Field::Null => None,
        Field::Bool(b) => Some(Value::Bool(*b)),
        Field::Byte(v) => Some(Value::Int(i64::from(*v))),
        Field::Short(v) => Some(Value::Int(i64::from(*v))),
        Field::Int(v) => Some(Value::Int(i64::from(*v))),
        Field::Long(v) => Some(Value::Int(*v)),
        Field::UByte(v) => Some(Value::Int(i64::from(*v))),
        Field::UShort(v) => Some(Value::Int(i64::from(*v))),
        Field::UInt(v) => Some(Value::Int(i64::from(*v))),
        Field::ULong(v) => i64::try_from(*v).ok().map(Value::Int),
        Field::Float(v) => {
            let f = f64::from(*v);
            f.is_finite().then_some(Value::Float(f))
        }
        Field::Double(v) => v.is_finite().then_some(Value::Float(*v)),
        Field::Str(s) => Some(Value::String(s.as_str().into())),
        other => Some(Value::String(other.to_string().into())),
    }
}

type ParquetRow = Vec<(String, Option<Value>)>;

fn read_parquet_rows(path: &Path) -> Result<Vec<ParquetRow>, String> {
    let file = File::open(path)
        .map_err(|err| format!("failed to open parquet file '{}': {err}", path.display()))?;
    let reader = SerializedFileReader::new(file)
        .map_err(|err| format!("failed to read parquet file '{}': {err}", path.display()))?;
    let iter = reader
        .get_row_iter(None)
        .map_err(|err| format!("failed to iterate parquet '{}': {err}", path.display()))?;
    let mut rows = Vec::new();
    for row_res in iter {
        let row = row_res
            .map_err(|err| format!("failed to decode row in '{}': {err}", path.display()))?;
        let mut out_row = Vec::new();
        for (col_name, field) in row.get_column_iter() {
            out_row.push((col_name.clone(), parquet_field_to_relate_value(field)));
        }
        rows.push(out_row);
    }
    Ok(rows)
}

const LOAD_BATCH_SIZE: usize = 1_000;

struct PrioraNodeRow {
    kind: Option<String>,
    props: BTreeMap<String, Value>,
}

struct PrioraEdgeRow {
    from: String,
    to: String,
    relation: String,
    props: BTreeMap<String, Value>,
}

fn parse_priora_nodes(rows: &[ParquetRow]) -> Result<Vec<PrioraNodeRow>, String> {
    let mut out = Vec::with_capacity(rows.len());
    for (idx, row) in rows.iter().enumerate() {
        let mut props: BTreeMap<String, Value> = BTreeMap::new();
        let mut kind: Option<String> = None;
        for (col, val) in row {
            match (col.as_str(), val) {
                ("kind", Some(Value::String(s))) => kind = Some(s.to_string()),
                (_, Some(v)) => {
                    props.insert(col.clone(), v.clone());
                }
                (_, None) => {}
            }
        }
        if !props.contains_key("id") {
            return Err(format!(
                "node row #{} missing required 'id' column",
                idx + 1
            ));
        }
        out.push(PrioraNodeRow { kind, props });
    }
    Ok(out)
}

fn parse_priora_edges(rows: &[ParquetRow]) -> Result<Vec<PrioraEdgeRow>, String> {
    let mut out = Vec::with_capacity(rows.len());
    for (idx, row) in rows.iter().enumerate() {
        let mut from: Option<String> = None;
        let mut to: Option<String> = None;
        let mut relation: Option<String> = None;
        let mut props: BTreeMap<String, Value> = BTreeMap::new();
        for (col, val) in row {
            match (col.as_str(), val) {
                ("from", Some(Value::String(s))) => from = Some(s.to_string()),
                ("to", Some(Value::String(s))) => to = Some(s.to_string()),
                ("relation", Some(Value::String(s))) => relation = Some(s.to_string()),
                (_, Some(v)) => {
                    props.insert(col.clone(), v.clone());
                }
                (_, None) => {}
            }
        }
        out.push(PrioraEdgeRow {
            from: from.ok_or_else(|| format!("edge row #{} missing 'from'", idx + 1))?,
            to: to.ok_or_else(|| format!("edge row #{} missing 'to'", idx + 1))?,
            relation: relation
                .ok_or_else(|| format!("edge row #{} missing 'relation'", idx + 1))?,
            props,
        });
    }
    Ok(out)
}

fn relate_map(props: BTreeMap<String, Value>) -> Value {
    Value::Map(props.into())
}

fn run_batch(
    conn: &mut Connection,
    query: &str,
    rows: Vec<Value>,
    what: &str,
) -> Result<(), String> {
    for chunk in rows.chunks(LOAD_BATCH_SIZE) {
        let params = BTreeMap::from([("rows".to_owned(), Value::List(chunk.to_vec().into()))]);
        conn.query_with_params(query, params)
            .map_err(|err| format!("failed to load {what} batch: {err}"))?;
    }
    Ok(())
}

fn node_match_pattern(alias: &str, kind: Option<&str>, id_field: &str) -> String {
    match kind {
        Some(label) => format!(
            "({alias}:{} {{id: row.{id_field}}})",
            cypher_ident(label)
        ),
        None => format!("({alias} {{id: row.{id_field}}})"),
    }
}

/// Load a pinned priora Parquet snapshot directory into in-memory Relate.
pub fn load_priora_snapshot(dir: &Path) -> Result<Connection, String> {
    let node_rows = read_parquet_rows(&dir.join("nodes.parquet"))?;
    let edge_rows = read_parquet_rows(&dir.join("edges.parquet"))?;
    let nodes = parse_priora_nodes(&node_rows)?;
    let edges = parse_priora_edges(&edge_rows)?;

    let db = Database::open(":memory:")
        .map_err(|err| format!("failed to open in-memory Relate database: {err}"))?;
    let mut conn = db
        .connect()
        .map_err(|err| format!("failed to connect to in-memory Relate database: {err}"))?;

    let mut nodes_by_kind: BTreeMap<Option<String>, Vec<Value>> = BTreeMap::new();
    let mut kind_by_id: BTreeMap<String, Option<String>> = BTreeMap::new();
    for node in nodes {
        if let Some(Value::String(id)) = node.props.get("id") {
            kind_by_id.insert(id.to_string(), node.kind.clone());
        }
        nodes_by_kind
            .entry(node.kind.clone())
            .or_default()
            .push(relate_map(node.props));
    }

    for kind in nodes_by_kind.keys().flatten() {
        let index_name = cypher_ident(&format!("priora_{kind}_id"));
        let query = format!(
            "CREATE INDEX {index_name} IF NOT EXISTS FOR (n:{}) ON (n.id)",
            cypher_ident(kind)
        );
        conn.query(&query)
            .map_err(|err| format!("failed to create priora {kind} id index: {err}"))?;
    }

    for (kind, rows) in nodes_by_kind {
        let query = match &kind {
            Some(label) => format!("UNWIND $rows AS props CREATE (n:{}) SET n = props", cypher_ident(label)),
            None => "UNWIND $rows AS props CREATE (n) SET n = props".to_owned(),
        };
        run_batch(&mut conn, &query, rows, "node")?;
    }

    type EdgeGroupKey = (String, Option<String>, Option<String>);
    let mut edges_by_group: BTreeMap<EdgeGroupKey, Vec<Value>> = BTreeMap::new();
    for edge in edges {
        let from_kind = kind_by_id.get(&edge.from).cloned().flatten();
        let to_kind = kind_by_id.get(&edge.to).cloned().flatten();
        let row = relate_map(BTreeMap::from([
            ("from".to_owned(), Value::String(edge.from.into())),
            ("to".to_owned(), Value::String(edge.to.into())),
            ("props".to_owned(), relate_map(edge.props)),
        ]));
        edges_by_group
            .entry((edge.relation, from_kind, to_kind))
            .or_default()
            .push(row);
    }

    for ((relation, from_kind, to_kind), rows) in edges_by_group {
        let left = node_match_pattern("a", from_kind.as_deref(), "from");
        let right = node_match_pattern("b", to_kind.as_deref(), "to");
        let query = format!(
            "UNWIND $rows AS row MATCH {left}, {right} CREATE (a)-[r:{}]->(b) SET r = row.props",
            cypher_ident(&relation)
        );
        run_batch(&mut conn, &query, rows, "edge")?;
    }

    Ok(conn)
}

/// Load the JSON graph fixture format used by the offline runner.
pub fn load_json_graph(path: &Path) -> Result<Connection, String> {
    let raw = std::fs::read_to_string(path)
        .map_err(|err| format!("failed to read JSON graph '{}': {err}", path.display()))?;
    let graph: JsonGraph = serde_json::from_str(&raw)
        .map_err(|err| format!("failed to parse JSON graph '{}': {err}", path.display()))?;

    let db = Database::open(":memory:")
        .map_err(|err| format!("failed to open in-memory Relate database: {err}"))?;
    let mut conn = db
        .connect()
        .map_err(|err| format!("failed to connect to in-memory Relate database: {err}"))?;

    for (idx, node) in graph.nodes.iter().enumerate() {
        let mut props: BTreeMap<String, Value> = BTreeMap::new();
        for (k, v) in &node.properties {
            if !v.is_null() {
                props.insert(k.clone(), json_to_relate_value(v)?);
            }
        }
        props.insert(
            TEMP_ID_PROP.to_owned(),
            Value::String(node.id.as_str().into()),
        );
        let mut node_labels: Vec<&str> = Vec::new();
        if !node.label.is_empty() {
            node_labels.push(node.label.as_str());
        }
        for lbl in &node.labels {
            if !lbl.is_empty() && !node_labels.contains(&lbl.as_str()) {
                node_labels.push(lbl.as_str());
            }
        }
        let query = if node_labels.is_empty() {
            "CREATE (n $props)".to_owned()
        } else {
            let label_expr = node_labels
                .iter()
                .map(|l| format!(":{}", cypher_ident(l)))
                .collect::<Vec<_>>()
                .join("");
            format!("CREATE (n{label_expr} $props)")
        };
        let params = BTreeMap::from([("props".to_owned(), Value::Map(props.into()))]);
        conn.query_with_params(&query, params)
            .map_err(|err| format!("failed to load JSON node #{}: {err}", idx + 1))?;
    }

    for (idx, edge) in graph.edges.iter().enumerate() {
        let mut props: BTreeMap<String, Value> = BTreeMap::new();
        for (k, v) in &edge.properties {
            if !v.is_null() {
                props.insert(k.clone(), json_to_relate_value(v)?);
            }
        }
        let query = format!(
            "MATCH (a {{{TEMP_ID_PROP}: $from}}), (b {{{TEMP_ID_PROP}: $to}}) \
             CREATE (a)-[:{} $props]->(b)",
            cypher_ident(&edge.rel_type)
        );
        let params = BTreeMap::from([
            ("from".to_owned(), Value::String(edge.from.as_str().into())),
            ("to".to_owned(), Value::String(edge.to.as_str().into())),
            ("props".to_owned(), Value::Map(props.into())),
        ]);
        conn.query_with_params(&query, params)
            .map_err(|err| format!("failed to load JSON edge #{}: {err}", idx + 1))?;
    }

    conn.query(&format!("MATCH (n) REMOVE n.{TEMP_ID_PROP}"))
        .map_err(|err| format!("failed to clean temporary node ids: {err}"))?;

    Ok(conn)
}

const UNIMPLEMENTED_PROCEDURE_NAMESPACES: &[&str] = &["apoc.", "gds."];

fn is_unimplemented_procedure_namespace(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    UNIMPLEMENTED_PROCEDURE_NAMESPACES
        .iter()
        .any(|prefix| lower.starts_with(prefix))
}

fn classify_error(err: &Error) -> (&'static str, &'static str, &'static str) {
    let info = error_info(err);
    let (error_class, _tck_class) = binding_error_metadata(err);

    if matches!(err, Error::Syntax(_)) || info.neo4j_code == "Neo.ClientError.Statement.SyntaxError"
    {
        return ("cypher_syntax_error", info.neo4j_code, error_class);
    }

    if info.neo4j_code == "Neo.ClientError.Statement.AccessMode"
        || error_class == "AccessMode"
        || error_class == "WriteOnReadOnlyAccessDatabase"
    {
        return ("write_blocked", info.neo4j_code, error_class);
    }

    let is_unsupported = match err {
        Error::ProcedureNotFound { name } => is_unimplemented_procedure_namespace(name),
        _ => info.neo4j_code.contains("Unsupported") || error_class.starts_with("Unsupported"),
    };
    if is_unsupported {
        return ("unsupported_by_engine", info.neo4j_code, error_class);
    }

    ("runtime_error", info.neo4j_code, error_class)
}

/// Execute one parameter-bound query after switching the connection to read mode.
pub fn execute_readonly(
    conn: &mut Connection,
    query: &str,
    params_json: &serde_json::Value,
) -> serde_json::Value {
    conn.set_access_mode(AccessMode::Read);
    let params = if params_json.is_null() {
        BTreeMap::new()
    } else {
        match params_from_value(params_json) {
            Ok(p) => p,
            Err(err) => {
                return serde_json::json!({
                    "ok": false,
                    "error_kind": "runtime_error",
                    "error": err,
                    "neo4j_code": "Neo.ClientError.Statement.ParameterMissing",
                    "error_class": "InvalidParams",
                });
            }
        }
    };

    match conn.query_with_params(query, params) {
        Ok(res) => {
            let columns = res.header.columns.clone();
            let rows: Vec<serde_json::Value> = res
                .rows
                .iter()
                .map(|row| {
                    let mut obj = serde_json::Map::new();
                    for (idx, col) in columns.iter().enumerate() {
                        let cell = row
                            .get(idx)
                            .map(relate_value_to_json)
                            .unwrap_or(serde_json::Value::Null);
                        obj.insert(col.clone(), cell);
                    }
                    serde_json::Value::Object(obj)
                })
                .collect();
            serde_json::json!({
                "ok": true,
                "columns": columns,
                "rows": rows,
            })
        }
        Err(err) => {
            let (error_kind, neo4j_code, error_class) = classify_error(&err);
            serde_json::json!({
                "ok": false,
                "error_kind": error_kind,
                "error": err.to_string(),
                "neo4j_code": neo4j_code,
                "error_class": error_class,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn classify_syntax_unsupported_write_and_runtime_errors() {
        let db = Database::open(":memory:").expect("open db");
        let mut conn = db.connect().expect("connect");

        let syntax_res = execute_readonly(&mut conn, "MATCH (n RETURN n", &serde_json::Value::Null);
        assert_eq!(syntax_res["ok"], false);
        assert_eq!(syntax_res["error_kind"], "cypher_syntax_error");

        let write_res = execute_readonly(
            &mut conn,
            "CREATE (n:Tmp {id: 'x'})",
            &serde_json::Value::Null,
        );
        assert_eq!(write_res["ok"], false);
        assert_eq!(write_res["error_kind"], "write_blocked");

        let unsupported_res = execute_readonly(
            &mut conn,
            "CALL apoc.meta.schema()",
            &serde_json::Value::Null,
        );
        assert_eq!(unsupported_res["ok"], false);
        assert_eq!(unsupported_res["error_kind"], "unsupported_by_engine");

        let runtime_res =
            execute_readonly(&mut conn, "RETURN 1 / 0 AS v", &serde_json::Value::Null);
        assert_eq!(runtime_res["ok"], false);
        assert_eq!(runtime_res["error_kind"], "runtime_error");
    }

    #[test]
    fn relate_handles_null_3vl_order_by_rel_uniqueness_and_mixed_types() {
        let db = Database::open(":memory:").expect("open db");
        let mut conn = db.connect().expect("connect");
        conn.query(
            "CREATE (a:Item {id: 'a', lic: 'Apache-2.0', n: 10}), \
                    (b:Item {id: 'b', n: 20}), \
                    (c:Item {id: 'c', lic: 'MIT', n: 30}), \
                    (a)-[:links]->(b)-[:links]->(c)",
        )
        .expect("seed");

        let r1 = execute_readonly(
            &mut conn,
            "MATCH (x:Item) WHERE x.lic <> 'Apache-2.0' RETURN x.id AS id",
            &serde_json::Value::Null,
        );
        assert_eq!(r1["ok"], true);
        assert_eq!(r1["rows"], serde_json::json!([{"id": "c"}]));

        let r2 = execute_readonly(
            &mut conn,
            "MATCH (x:Item) RETURN x.id AS id ORDER BY x.id DESC LIMIT 2",
            &serde_json::Value::Null,
        );
        assert_eq!(r2["ok"], true);
        assert_eq!(r2["rows"], serde_json::json!([{"id": "c"}, {"id": "b"}]));

        let r3 = execute_readonly(
            &mut conn,
            "MATCH (x:Item)-[:links]-(y:Item)-[:links]-(z:Item) \
             RETURN x.id AS x, y.id AS y, z.id AS z ORDER BY x.id ASC",
            &serde_json::Value::Null,
        );
        assert_eq!(r3["ok"], true);
        assert_eq!(
            r3["rows"],
            serde_json::json!([
                {"x": "a", "y": "b", "z": "c"},
                {"x": "c", "y": "b", "z": "a"}
            ])
        );

        let r4 = execute_readonly(
            &mut conn,
            "MATCH (x:Item) WHERE x.n > '10' RETURN x.id AS id",
            &serde_json::Value::Null,
        );
        assert_eq!(r4["ok"], true);
        assert_eq!(r4["rows"], serde_json::json!([]));
    }

    #[test]
    fn load_json_graph_supports_multi_label_nodes() {
        let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/plm/fixtures/deskfan_eol.graph.json");
        let mut conn = load_json_graph(&fixture).expect("load multi-label PLM fixture");
        let res = execute_readonly(
            &mut conn,
            "MATCH (eco:ECO)-[:AFFECTS]->(item:Item) \
             WHERE eco.eco_id = 'DEMO-ECO-FAN-01' \
             RETURN item.part_number AS pn ORDER BY pn ASC",
            &serde_json::Value::Null,
        );
        assert_eq!(res["ok"], true);
        assert_eq!(
            res["rows"],
            serde_json::json!([
                {"pn": "DEMO-BRKT-01"},
                {"pn": "DEMO-FAN-100"},
                {"pn": "DEMO-FAN-200"},
                {"pn": "DEMO-FAN-300"}
            ])
        );
    }
}
