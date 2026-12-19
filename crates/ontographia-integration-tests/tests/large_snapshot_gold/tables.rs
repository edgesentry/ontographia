use parquet::file::reader::{FileReader, SerializedFileReader};
use parquet::record::Field;
use serde_json::{Map, Value as JsonValue};
use std::collections::HashMap;
use std::fs::File;
use std::path::Path;

pub type JsonRow = Map<String, JsonValue>;

#[derive(Debug)]
pub struct PrioraTables {
    pub nodes: Vec<JsonRow>,
    pub edges: Vec<JsonRow>,
    node_index: HashMap<String, usize>,
    out_index: HashMap<(String, String), Vec<usize>>,
    in_index: HashMap<(String, String), Vec<usize>>,
}

impl PrioraTables {
    pub fn load(snapshot_dir: &Path) -> Self {
        let nodes = read_parquet_json_rows(&snapshot_dir.join("nodes.parquet"));
        let edges = read_parquet_json_rows(&snapshot_dir.join("edges.parquet"));
        let mut node_index = HashMap::new();
        for (idx, row) in nodes.iter().enumerate() {
            if let Some(id) = str_prop(row, "id") {
                node_index.insert(id.to_owned(), idx);
            }
        }
        let mut out_index: HashMap<(String, String), Vec<usize>> = HashMap::new();
        let mut in_index: HashMap<(String, String), Vec<usize>> = HashMap::new();
        for (idx, edge) in edges.iter().enumerate() {
            if let (Some(from), Some(to), Some(relation)) = (
                str_prop(edge, "from"),
                str_prop(edge, "to"),
                str_prop(edge, "relation"),
            ) {
                out_index
                    .entry((from.to_owned(), relation.to_owned()))
                    .or_default()
                    .push(idx);
                in_index
                    .entry((to.to_owned(), relation.to_owned()))
                    .or_default()
                    .push(idx);
            }
        }
        Self {
            nodes,
            edges,
            node_index,
            out_index,
            in_index,
        }
    }

    pub fn node(&self, id: &str) -> Option<&JsonRow> {
        self.node_index.get(id).map(|idx| &self.nodes[*idx])
    }

    pub fn nodes_of_kind<'a>(&'a self, kind: &'a str) -> impl Iterator<Item = &'a JsonRow> + 'a {
        self.nodes
            .iter()
            .filter(move |row| str_prop(row, "kind") == Some(kind))
    }

    pub fn out_edges<'a>(
        &'a self,
        from: &'a str,
        relation: &'a str,
    ) -> impl Iterator<Item = &'a JsonRow> + 'a {
        let key = (from.to_owned(), relation.to_owned());
        self.out_index
            .get(&key)
            .into_iter()
            .flatten()
            .map(|idx| &self.edges[*idx])
    }

    pub fn in_edges<'a>(
        &'a self,
        to: &'a str,
        relation: &'a str,
    ) -> impl Iterator<Item = &'a JsonRow> + 'a {
        let key = (to.to_owned(), relation.to_owned());
        self.in_index
            .get(&key)
            .into_iter()
            .flatten()
            .map(|idx| &self.edges[*idx])
    }
}

pub fn read_parquet_json_rows(path: &Path) -> Vec<JsonRow> {
    let file = File::open(path).unwrap_or_else(|err| panic!("open {}: {err}", path.display()));
    let reader = SerializedFileReader::new(file)
        .unwrap_or_else(|err| panic!("read {}: {err}", path.display()));
    let iter = reader
        .get_row_iter(None)
        .unwrap_or_else(|err| panic!("iterate {}: {err}", path.display()));
    let mut rows = Vec::new();
    for row_result in iter {
        let row = row_result.expect("parquet row");
        let mut out = JsonRow::new();
        for (name, field) in row.get_column_iter() {
            out.insert(name.clone(), parquet_field_to_json(field));
        }
        rows.push(out);
    }
    rows
}

fn parquet_field_to_json(field: &Field) -> JsonValue {
    match field {
        Field::Null => JsonValue::Null,
        Field::Bool(value) => JsonValue::Bool(*value),
        Field::Byte(value) => JsonValue::from(*value),
        Field::Short(value) => JsonValue::from(*value),
        Field::Int(value) => JsonValue::from(*value),
        Field::Long(value) => JsonValue::from(*value),
        Field::UByte(value) => JsonValue::from(*value),
        Field::UShort(value) => JsonValue::from(*value),
        Field::UInt(value) => JsonValue::from(*value),
        Field::ULong(value) => JsonValue::from(*value),
        Field::Float(value) => JsonValue::from(*value),
        Field::Double(value) => JsonValue::from(*value),
        Field::Decimal(_) => JsonValue::String(field.to_string()),
        Field::Str(value) => JsonValue::String(value.clone()),
        Field::Bytes(bytes) => JsonValue::String(String::from_utf8_lossy(bytes.data()).to_string()),
        Field::Date(value) => JsonValue::from(*value),
        Field::TimestampMicros(value) => JsonValue::from(*value),
        Field::TimestampMillis(value) => JsonValue::from(*value),
        Field::Group(_) | Field::ListInternal(_) | Field::MapInternal(_) => {
            JsonValue::String(field.to_string())
        }
        other => JsonValue::String(other.to_string()),
    }
}

pub fn str_prop<'a>(row: &'a JsonRow, key: &str) -> Option<&'a str> {
    match row.get(key) {
        Some(JsonValue::String(value)) => Some(value.as_str()),
        _ => None,
    }
}

pub fn i64_prop(row: &JsonRow, key: &str) -> Option<i64> {
    row.get(key).and_then(JsonValue::as_i64)
}

pub fn f64_prop(row: &JsonRow, key: &str) -> Option<f64> {
    row.get(key).and_then(JsonValue::as_f64)
}

pub fn object(entries: Vec<(&str, JsonValue)>) -> JsonRow {
    entries
        .into_iter()
        .map(|(key, value)| (key.to_owned(), value))
        .collect()
}

pub fn dataset_robot_ids(tables: &PrioraTables, dataset_id: &str) -> Vec<String> {
    tables
        .out_edges(dataset_id, "uses")
        .filter_map(|edge| str_prop(edge, "to").map(str::to_owned))
        .collect()
}

pub fn datasets_using_robot(tables: &PrioraTables, robot_id: &str) -> Vec<String> {
    tables
        .in_edges(robot_id, "uses")
        .filter_map(|edge| str_prop(edge, "from").map(str::to_owned))
        .collect()
}

pub fn sort_rows_by_string(rows: &mut [JsonRow], key: &str) {
    rows.sort_by(|left, right| {
        str_prop(left, key)
            .unwrap_or("")
            .cmp(str_prop(right, key).unwrap_or(""))
    });
}

pub fn dedup_rows(rows: Vec<JsonRow>) -> Vec<JsonRow> {
    let mut seen = std::collections::BTreeSet::new();
    let mut out = Vec::new();
    for row in rows {
        let encoded = JsonValue::Object(row.clone()).to_string();
        if seen.insert(encoded) {
            out.push(row);
        }
    }
    out
}
