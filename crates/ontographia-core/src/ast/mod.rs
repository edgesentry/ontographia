use crate::intent::{AggregateFn, Direction, FilterOp};
use indexmap::IndexMap;
use serde::Serialize;

/// Query AST produced by [`crate::validate::build_ast`] from a
/// [`crate::validate::ValidatedIntent`].
///
/// All fields (and those of the nested node types) are crate-private and the
/// types do not implement `Deserialize`, so the only way to obtain a
/// `QueryAst` outside `ontographia-core` is `build_ast`. This keeps the
/// `Intent -> ValidatedIntent -> QueryAst -> EmittedQuery` boundary enforced at
/// compile time.
///
/// A struct literal does not compile outside the crate:
///
/// ```compile_fail,E0451
/// use ontographia_core::ast::{MatchClause, QueryAst};
///
/// fn forge(match_clause: MatchClause) -> QueryAst {
///     QueryAst {
///         match_clause,
///         filters: vec![],
///         not_exists: vec![],
///         returns: vec![],
///         distinct: false,
///         order_by: None,
///         limit: None,
///         skip: None,
///     }
/// }
/// ```
///
/// Neither does mutating a field in place:
///
/// ```compile_fail,E0616
/// use ontographia_core::ast::QueryAst;
///
/// fn tamper(ast: &mut QueryAst) {
///     ast.limit = Some(u32::MAX);
/// }
/// ```
///
/// Nested nodes cannot be forged either:
///
/// ```compile_fail,E0451
/// use ontographia_core::ast::MatchClause;
///
/// fn forge() -> MatchClause {
///     MatchClause { optional: false, patterns: vec![] }
/// }
/// ```
///
/// ```compile_fail,E0639
/// use ontographia_core::ast::ReturnExpr;
///
/// fn forge() -> ReturnExpr {
///     ReturnExpr::Node { alias: "n) DETACH DELETE n //".into() }
/// }
/// ```
///
/// And it cannot be deserialized from untrusted JSON:
///
/// ```compile_fail,E0277
/// use ontographia_core::ast::QueryAst;
///
/// fn forge(v: serde_json::Value) -> QueryAst {
///     serde_json::from_value(v).unwrap()
/// }
/// ```
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct QueryAst {
    pub(crate) match_clause: MatchClause,
    pub(crate) filters: Vec<FilterNode>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) not_exists: Vec<SubPatternNode>,
    pub(crate) returns: Vec<ReturnNode>,
    #[serde(default)]
    pub(crate) distinct: bool,
    pub(crate) order_by: Option<OrderByNode>,
    pub(crate) limit: Option<u32>,
    pub(crate) skip: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MatchClause {
    pub(crate) optional: bool,
    pub(crate) patterns: Vec<PatternNode>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PatternNode {
    pub(crate) nodes: Vec<NodePattern>,
    pub(crate) relationships: Vec<RelPattern>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct NodePattern {
    pub(crate) alias: String,
    pub(crate) labels: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RelPattern {
    pub(crate) alias: Option<String>,
    pub(crate) rel_type: String,
    pub(crate) direction: Direction,
    pub(crate) min_hops: Option<u32>,
    pub(crate) max_hops: Option<u32>,
}

/// Negated correlated sub-pattern. The correlated node has empty `labels`
/// (rendered as a bare variable such as `(part)`).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SubPatternNode {
    pub(crate) pattern: PatternNode,
    pub(crate) filters: Vec<FilterNode>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FilterNode {
    pub(crate) alias: String,
    pub(crate) property: String,
    pub(crate) op: FilterOp,
    pub(crate) param_name: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ReturnNode {
    pub(crate) expr: ReturnExpr,
    pub(crate) alias: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub enum ReturnExpr {
    #[non_exhaustive]
    Property { alias: String, property: String },
    #[non_exhaustive]
    Node { alias: String },
    #[non_exhaustive]
    Aggregate {
        func: AggregateFn,
        alias: String,
        property: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct OrderByNode {
    pub(crate) alias: String,
    pub(crate) property: Option<String>,
    pub(crate) descending: bool,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct EmittedQuery {
    pub query: String,
    pub params: IndexMap<String, serde_json::Value>,
}
