use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Intent {
    pub start: NodeRef,
    #[serde(default)]
    pub traverse: Vec<TraverseStep>,
    #[serde(default)]
    pub filter: Vec<FilterExpr>,
    /// Correlated `NOT EXISTS { MATCH … }` sub-patterns, joined with `AND`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub not_exists: Vec<SubPattern>,
    pub r#return: Vec<ReturnItem>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order_by: Option<OrderBy>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skip: Option<u32>,
    #[serde(default)]
    pub optional: bool,
    /// When true, emit `RETURN DISTINCT` to deduplicate projected rows.
    #[serde(default)]
    pub distinct: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NodeRef {
    pub class: String,
    pub alias: String,
}

/// One correlated `NOT EXISTS { MATCH … }` sub-pattern.
///
/// Same shape as the main pattern. At least one alias must be bound in the main
/// pattern (the correlated alias); every other alias is new and unique across
/// the whole Intent. At least one traverse step is required.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SubPattern {
    pub start: NodeRef,
    #[serde(default)]
    pub traverse: Vec<TraverseStep>,
    #[serde(default)]
    pub filter: Vec<FilterExpr>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TraverseStep {
    pub relationship: String,
    /// `out`: hop along the declared edge; `in`: reverse hop; `both`: either end when unambiguous.
    pub direction: Direction,
    /// Names an already-bound NODE alias (`start.alias` or an earlier step's
    /// `to.alias`) as this step's origin. When omitted, the origin is the
    /// previous step's `to` (or `start` for the first step): the linear meaning.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    pub to: NodeRef,
    /// Relationship variable, usable in filter / return / order_by to read a
    /// property of the traversed relationship itself (issue #190). Single-hop
    /// steps only; not supported inside `not_exists`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alias: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_hops: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_hops: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Direction {
    /// Current node must match the relationship `from_class`; neighbor `to.class` must match `to_class`.
    Out,
    /// Current node must match the relationship `to_class`; neighbor `to.class` must match `from_class`.
    In,
    /// Either orientation when the current class matches one end and `to.class` matches the other.
    Both,
}

impl Direction {
    pub fn as_str(self) -> &'static str {
        match self {
            Direction::Out => "out",
            Direction::In => "in",
            Direction::Both => "both",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FilterExpr {
    pub alias: String,
    pub property: String,
    pub op: FilterOp,
    pub value: serde_json::Value,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum FilterOp {
    Eq,
    Neq,
    Lt,
    Lte,
    Gt,
    Gte,
    In,
    Contains,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReturnItem {
    pub alias: String,
    /// Scalar property name to project. Required for node and relationship
    /// return items unless `aggregate` is `count`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub property: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aggregate: Option<AggregateFn>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub as_name: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum AggregateFn {
    Count,
    Collect,
    Sum,
    Avg,
    Min,
    Max,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OrderBy {
    pub alias: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub property: Option<String>,
    #[serde(default)]
    pub descending: bool,
}

#[cfg(test)]
mod tests {
    use super::Intent;

    fn parse(v: serde_json::Value) -> Result<Intent, serde_json::Error> {
        serde_json::from_value(v)
    }

    #[test]
    fn accepts_known_keys() {
        let intent = parse(serde_json::json!({
            "start": {"class": "Product", "alias": "p"},
            "traverse": [{"relationship": "has_part", "direction": "out",
                          "to": {"class": "Part", "alias": "part"}, "min_hops": 1, "max_hops": 1}],
            "filter": [{"alias": "p", "property": "sku", "op": "eq", "value": "SPX-100"}],
            "return": [{"alias": "part", "property": "name", "as_name": "n"}],
            "order_by": {"alias": "part", "property": "name", "descending": true},
            "limit": 20, "skip": 0, "optional": false
        }));
        assert!(intent.is_ok(), "{intent:?}");
    }

    #[test]
    fn accepts_not_exists_sub_pattern() {
        let intent = parse(serde_json::json!({
            "start": {"class": "Part", "alias": "part"},
            "filter": [{"alias": "part", "property": "category_slug", "op": "eq",
                        "value": "fasteners-and-hardware"}],
            "not_exists": [{
                "start": {"class": "Usage", "alias": "u"},
                "traverse": [{"relationship": "USES_ITEM", "direction": "out",
                              "to": {"class": "Part", "alias": "part"}}],
                "filter": [{"alias": "u", "property": "match_method", "op": "eq", "value": "exact"}]
            }],
            "return": [{"alias": "part", "property": "name", "as_name": "part"}],
            "limit": 200
        }));
        assert!(intent.is_ok(), "{intent:?}");
        let intent = intent.unwrap();
        assert_eq!(intent.not_exists.len(), 1);
        assert_eq!(intent.not_exists[0].traverse.len(), 1);
        assert_eq!(intent.not_exists[0].filter.len(), 1);
    }

    #[test]
    fn omits_not_exists_when_serializing_an_intent_without_one() {
        let intent = parse(serde_json::json!({
            "start": {"class": "Part", "alias": "part"},
            "return": [{"alias": "part"}]
        }))
        .unwrap();
        let value = serde_json::to_value(&intent).unwrap();
        assert!(value.get("not_exists").is_none(), "{value}");
    }

    #[test]
    fn accepts_relationship_alias_on_traverse_step() {
        // Issue #190: the relationship variable binds a traversed relationship
        // so its properties can be filtered / returned.
        let intent = parse(serde_json::json!({
            "start": {"class": "Dataset", "alias": "d"},
            "traverse": [{"relationship": "uses", "direction": "out", "alias": "link",
                          "to": {"class": "Robot", "alias": "robot"}}],
            "return": [{"alias": "link", "property": "asserting_source"}]
        }))
        .unwrap();
        assert_eq!(intent.traverse[0].alias.as_deref(), Some("link"));

        // Omitted on steps without one, so older Intent JSON is unchanged.
        let value = serde_json::to_value(&intent).unwrap();
        let steps = value["traverse"].as_array().unwrap();
        assert!(
            steps[0].as_object().unwrap().contains_key("alias"),
            "{value}"
        );
    }

    #[test]
    fn omits_alias_when_serializing_a_step_without_one() {
        let intent = parse(serde_json::json!({
            "start": {"class": "Product", "alias": "p"},
            "traverse": [{"relationship": "has_part", "direction": "out",
                          "to": {"class": "Part", "alias": "part"}}],
            "return": [{"alias": "part", "property": "name"}]
        }))
        .unwrap();
        let value = serde_json::to_value(&intent).unwrap();
        let step = &value["traverse"][0];
        assert!(step.as_object().unwrap().get("alias").is_none(), "{step}");
    }

    #[test]
    fn rejects_unknown_key_inside_not_exists_entry() {
        let err = parse(serde_json::json!({
            "start": {"class": "Part", "alias": "part"},
            "not_exists": [{
                "start": {"class": "Usage", "alias": "u"},
                "traverse": [{"relationship": "USES_ITEM", "direction": "out",
                              "to": {"class": "Part", "alias": "part"}}],
                "filters": [{"alias": "u", "property": "match_method", "op": "eq", "value": "x"}]
            }],
            "return": [{"alias": "part"}]
        }))
        .unwrap_err()
        .to_string();
        assert!(err.contains("unknown field `filters`"), "{err}");
    }

    #[test]
    fn rejects_unknown_top_level_key() {
        // Regression for #81: `filters` used to be silently ignored, dropping the filter.
        let err = parse(serde_json::json!({
            "start": {"class": "Product", "alias": "p"},
            "filters": [{"alias": "p", "property": "sku", "op": "eq", "value": "x"}],
            "return": [{"alias": "p"}]
        }))
        .unwrap_err()
        .to_string();
        assert!(err.contains("unknown field `filters`"), "{err}");
    }

    #[test]
    fn rejects_unknown_nested_keys() {
        let cases = [
            (
                "as",
                serde_json::json!({
                "start": {"class": "P", "alias": "p"},
                "return": [{"alias": "p", "as": "x"}]}),
            ),
            (
                "label",
                serde_json::json!({
                "start": {"class": "P", "alias": "p", "label": "x"},
                "return": [{"alias": "p"}]}),
            ),
            (
                "dir",
                serde_json::json!({
                "start": {"class": "P", "alias": "p"},
                "traverse": [{"relationship": "r", "direction": "out", "dir": "out",
                              "to": {"class": "Q", "alias": "q"}}],
                "return": [{"alias": "p"}]}),
            ),
            (
                "operator",
                serde_json::json!({
                "start": {"class": "P", "alias": "p"},
                "filter": [{"alias": "p", "property": "a", "op": "eq", "value": 1, "operator": "="}],
                "return": [{"alias": "p"}]}),
            ),
            (
                "desc",
                serde_json::json!({
                "start": {"class": "P", "alias": "p"},
                "return": [{"alias": "p"}],
                "order_by": {"alias": "p", "desc": true}}),
            ),
        ];
        for (key, v) in cases {
            let err = parse(v).unwrap_err().to_string();
            assert!(
                err.contains(&format!("unknown field `{key}`")),
                "{key}: {err}"
            );
        }
    }
}
