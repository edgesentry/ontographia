use super::{ValueLinkError, ValueLinkFilter};
use serde::{Deserialize, Serialize};

/// One parameter-bound, read-only count query used by value linking.
///
/// Class labels and property names are ontology-controlled identifiers in the
/// Cypher text. The filter literal is carried only in `params["value"]` and is
/// never interpolated into the query string.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LookupQuery {
    pub cypher: String,
    pub params: serde_json::Map<String, serde_json::Value>,
}

/// Read-only graph lookup abstraction supplied by the caller.
pub trait ValueLookup {
    fn count(&self, query: &LookupQuery) -> Result<u64, String>;
}

fn backtick_ident(name: &str) -> String {
    let mut out = String::with_capacity(name.len() + 2);
    out.push('`');
    for ch in name.chars() {
        if ch == '`' {
            out.push_str("``");
        } else {
            out.push(ch);
        }
    }
    out.push('`');
    out
}

fn lookup_query(class: &str, property: &str, value: &str) -> LookupQuery {
    let mut params = serde_json::Map::new();
    params.insert(
        "value".to_string(),
        serde_json::Value::String(value.to_string()),
    );
    LookupQuery {
        cypher: format!(
            "MATCH (n:{}) WHERE n.{} = $value RETURN count(n) AS c",
            backtick_ident(class),
            backtick_ident(property)
        ),
        params,
    }
}

pub(super) fn count_value(
    lookup: &dyn ValueLookup,
    filter: &ValueLinkFilter,
    class: &str,
    property: &str,
) -> Result<u64, Box<ValueLinkError>> {
    let query = lookup_query(class, property, &filter.value);
    lookup
        .count(&query)
        .map_err(|message| Box::new(ValueLinkError::lookup_error(filter.clone(), message)))
}
