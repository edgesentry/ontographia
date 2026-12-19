use crate::ast::{
    EmittedQuery, FilterNode, MatchClause, NodePattern, PatternNode, QueryAst, RelPattern,
    ReturnExpr, ReturnNode,
};
use crate::emit::QueryEmitter;
use crate::error::Result;
use crate::intent::Direction;
use indexmap::IndexMap;

pub struct Cypher25Emitter;

fn is_safe_unquoted_ident(name: &str) -> bool {
    let mut chars = name.chars();
    match chars.next() {
        Some(c) if c.is_ascii_alphabetic() || c == '_' => {}
        _ => return false,
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Emit a Cypher identifier. Safe unquoted names stay unquoted (stable output);
/// anything else is backtick-quoted with embedded backticks doubled so hostile
/// Intent fragments cannot break out of identifier positions.
pub(crate) fn render_ident(name: &str) -> String {
    if is_safe_unquoted_ident(name) {
        name.to_string()
    } else {
        let mut out = String::with_capacity(name.len() * 2 + 2);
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
}

impl QueryEmitter for Cypher25Emitter {
    fn emit(
        &self,
        ast: &QueryAst,
        params: &IndexMap<String, serde_json::Value>,
    ) -> Result<EmittedQuery> {
        let mut parts = vec!["CYPHER 25".to_string()];

        let match_kw = if ast.match_clause.optional {
            "OPTIONAL MATCH"
        } else {
            "MATCH"
        };
        parts.push(format!(
            "{} {}",
            match_kw,
            render_patterns(&ast.match_clause)
        ));

        let predicates = render_predicates(ast);
        if !predicates.is_empty() {
            parts.push(format!("FILTER {}", predicates.join(" AND ")));
        }

        let return_kw = if ast.distinct {
            "RETURN DISTINCT"
        } else {
            "RETURN"
        };
        parts.push(format!("{} {}", return_kw, render_returns(&ast.returns)));

        if let Some(order) = &ast.order_by {
            let prop = order
                .property
                .as_ref()
                .map(|p| format!(".{}", render_ident(p)))
                .unwrap_or_default();
            // Direction is only ASC/DESC (from a boolean on the AST).
            let dir = if order.descending { " DESC" } else { " ASC" };
            parts.push(format!(
                "ORDER BY {}{}{}",
                render_ident(&order.alias),
                prop,
                dir
            ));
        }

        if let Some(skip) = ast.skip {
            parts.push(format!("SKIP {}", skip));
        }
        if let Some(limit) = ast.limit {
            parts.push(format!("LIMIT {}", limit));
        }

        Ok(EmittedQuery {
            query: parts.join("\n"),
            params: params.clone(),
        })
    }
}

/// Main filters followed by one `NOT EXISTS { MATCH … }` predicate per
/// `not_exists` entry, in Intent order.
fn render_predicates(ast: &QueryAst) -> Vec<String> {
    let mut predicates = Vec::new();
    if !ast.filters.is_empty() {
        predicates.push(render_filters(&ast.filters));
    }
    for sub in &ast.not_exists {
        let mut inner = format!("MATCH {}", render_pattern(&sub.pattern));
        if !sub.filters.is_empty() {
            inner.push_str(&format!(" FILTER {}", render_filters(&sub.filters)));
        }
        predicates.push(format!("NOT EXISTS {{ {inner} }}"));
    }
    predicates
}

fn render_patterns(match_clause: &MatchClause) -> String {
    match_clause
        .patterns
        .iter()
        .map(render_pattern)
        .collect::<Vec<_>>()
        .join(", ")
}

fn render_pattern(pattern: &PatternNode) -> String {
    let mut out = String::new();
    for (i, node) in pattern.nodes.iter().enumerate() {
        if i > 0 {
            let rel = &pattern.relationships[i - 1];
            out.push_str(&render_rel(rel));
        }
        out.push_str(&render_node(node));
    }
    out
}

fn render_node(node: &NodePattern) -> String {
    let labels = node
        .labels
        .iter()
        .map(|l| format!(":{}", render_ident(l)))
        .collect::<Vec<_>>()
        .join("");
    format!("({}{})", render_ident(&node.alias), labels)
}

fn render_rel(rel: &RelPattern) -> String {
    let ty = render_ident(&rel.rel_type);
    // Relationship variable (`-[link:uses]->`) for reading relationship
    // properties; empty for the plain `[:uses]` form.
    let var = rel.alias.as_deref().map(render_ident).unwrap_or_default();
    let rel_part = if let (Some(min), Some(max)) = (rel.min_hops, rel.max_hops) {
        if min == max && min == 1 {
            format!("{var}:{ty}")
        } else {
            format!("{var}:{ty}*{min}..{max}")
        }
    } else {
        format!("{var}:{ty}")
    };

    match rel.direction {
        Direction::Out => format!("-[{}]->", rel_part),
        Direction::In => format!("<-[{}]-", rel_part),
        Direction::Both => format!("-[{}]-", rel_part),
    }
}

pub(crate) fn render_filters(filters: &[FilterNode]) -> String {
    let mut out = String::with_capacity(filters.len() * 32);
    for (i, f) in filters.iter().enumerate() {
        if i > 0 {
            out.push_str(" AND ");
        }
        let op = match f.op {
            crate::intent::FilterOp::Eq => "=",
            crate::intent::FilterOp::Neq => "<>",
            crate::intent::FilterOp::Lt => "<",
            crate::intent::FilterOp::Lte => "<=",
            crate::intent::FilterOp::Gt => ">",
            crate::intent::FilterOp::Gte => ">=",
            crate::intent::FilterOp::In => "IN",
            crate::intent::FilterOp::Contains => "CONTAINS",
        };
        out.push_str(&render_ident(&f.alias));
        out.push('.');
        out.push_str(&render_ident(&f.property));
        out.push(' ');
        out.push_str(op);
        out.push_str(" $");
        out.push_str(&f.param_name);
    }
    out
}

fn render_returns(returns: &[ReturnNode]) -> String {
    returns
        .iter()
        .map(|r| match &r.expr {
            ReturnExpr::Property { alias, property } => {
                let base = format!("{}.{}", render_ident(alias), render_ident(property));
                r.alias
                    .as_ref()
                    .map(|a| format!("{} AS {}", base, render_ident(a)))
                    .unwrap_or(base)
            }
            ReturnExpr::Node { alias } => r
                .alias
                .as_ref()
                .map(|a| format!("{} AS {}", render_ident(alias), render_ident(a)))
                .unwrap_or_else(|| render_ident(alias)),
            ReturnExpr::Aggregate {
                func,
                alias,
                property,
            } => {
                let a = render_ident(alias);
                let func_name = match func {
                    crate::intent::AggregateFn::Count => "count",
                    crate::intent::AggregateFn::Collect => "collect",
                    crate::intent::AggregateFn::Sum => "sum",
                    crate::intent::AggregateFn::Avg => "avg",
                    crate::intent::AggregateFn::Min => "min",
                    crate::intent::AggregateFn::Max => "max",
                };
                let inner = match property {
                    Some(p) => format!("{}({}.{})", func_name, a, render_ident(p)),
                    None => format!("{}({})", func_name, a),
                };
                r.alias
                    .as_ref()
                    .map(|as_name| format!("{} AS {}", inner, render_ident(as_name)))
                    .unwrap_or(inner)
            }
        })
        .collect::<Vec<_>>()
        .join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ast::{FilterNode, PatternNode};
    use crate::intent::{AggregateFn, FilterOp};

    #[test]
    fn emits_cypher25_with_filter() {
        let ast = QueryAst {
            match_clause: MatchClause {
                optional: false,
                patterns: vec![PatternNode {
                    nodes: vec![
                        NodePattern {
                            alias: "p".into(),
                            labels: vec!["Person".into()],
                        },
                        NodePattern {
                            alias: "friend".into(),
                            labels: vec!["Person".into()],
                        },
                    ],
                    relationships: vec![RelPattern {
                        alias: None,
                        rel_type: "knows".into(),
                        direction: Direction::Out,
                        min_hops: None,
                        max_hops: None,
                    }],
                }],
            },
            filters: vec![FilterNode {
                alias: "p".into(),
                property: "age".into(),
                op: FilterOp::Gte,
                param_name: "param_0".into(),
            }],
            not_exists: vec![],
            returns: vec![ReturnNode {
                expr: ReturnExpr::Property {
                    alias: "friend".into(),
                    property: "name".into(),
                },
                alias: Some("name".into()),
            }],
            distinct: false,
            order_by: None,
            limit: Some(10),
            skip: None,
        };

        let mut params = IndexMap::new();
        params.insert("param_0".into(), serde_json::json!(30));

        let emitted = Cypher25Emitter.emit(&ast, &params).unwrap();
        assert_eq!(
            emitted.query,
            "CYPHER 25\n\
             MATCH (p:Person)-[:knows]->(friend:Person)\n\
             FILTER p.age >= $param_0\n\
             RETURN friend.name AS name\n\
             LIMIT 10"
        );
        assert!(emitted.query.starts_with("CYPHER 25"));
        assert!(emitted.query.contains("FILTER p.age >= $param_0"));
        assert!(emitted.query.contains("LIMIT 10"));
    }

    #[test]
    fn emits_variable_length_path() {
        let ast = QueryAst {
            match_clause: MatchClause {
                optional: false,
                patterns: vec![PatternNode {
                    nodes: vec![
                        NodePattern {
                            alias: "a".into(),
                            labels: vec!["Person".into()],
                        },
                        NodePattern {
                            alias: "b".into(),
                            labels: vec!["Person".into()],
                        },
                    ],
                    relationships: vec![RelPattern {
                        alias: None,
                        rel_type: "knows".into(),
                        direction: Direction::Out,
                        min_hops: Some(1),
                        max_hops: Some(3),
                    }],
                }],
            },
            filters: vec![],
            not_exists: vec![],
            returns: vec![ReturnNode {
                expr: ReturnExpr::Node { alias: "b".into() },
                alias: None,
            }],
            distinct: false,
            order_by: None,
            limit: None,
            skip: None,
        };

        let emitted = Cypher25Emitter.emit(&ast, &IndexMap::new()).unwrap();
        assert!(emitted.query.contains("knows*1..3"));
    }

    /// Issue #190: a relationship variable renders as `-[link:uses]->` in
    /// every direction, and its properties read as `link.prop` in every clause.
    #[test]
    fn emits_relationship_alias_in_all_directions() {
        for (direction, expected) in [
            (Direction::Out, "(d:Dataset)-[link:uses]->(r:Robot)"),
            (Direction::In, "(d:Dataset)<-[link:uses]-(r:Robot)"),
            (Direction::Both, "(d:Dataset)-[link:uses]-(r:Robot)"),
        ] {
            let ast = QueryAst {
                match_clause: MatchClause {
                    optional: false,
                    patterns: vec![PatternNode {
                        nodes: vec![
                            NodePattern {
                                alias: "d".into(),
                                labels: vec!["Dataset".into()],
                            },
                            NodePattern {
                                alias: "r".into(),
                                labels: vec!["Robot".into()],
                            },
                        ],
                        relationships: vec![RelPattern {
                            alias: Some("link".into()),
                            rel_type: "uses".into(),
                            direction,
                            min_hops: None,
                            max_hops: None,
                        }],
                    }],
                },
                filters: vec![FilterNode {
                    alias: "link".into(),
                    property: "asserting_source".into(),
                    op: FilterOp::Eq,
                    param_name: "param_0".into(),
                }],
                not_exists: vec![],
                returns: vec![ReturnNode {
                    expr: ReturnExpr::Property {
                        alias: "link".into(),
                        property: "asserting_source".into(),
                    },
                    alias: Some("source".into()),
                }],
                distinct: false,
                order_by: Some(crate::ast::OrderByNode {
                    alias: "link".into(),
                    property: Some("asserting_source".into()),
                    descending: false,
                }),
                limit: None,
                skip: None,
            };

            let mut params = IndexMap::new();
            params.insert("param_0".into(), serde_json::json!("https://example.org/d"));
            let emitted = Cypher25Emitter.emit(&ast, &params).unwrap();
            let q = &emitted.query;
            assert!(q.contains(expected), "direction {direction:?}: {q}");
            assert!(
                q.contains("FILTER link.asserting_source = $param_0"),
                "direction {direction:?}: {q}"
            );
            assert!(
                q.contains("RETURN link.asserting_source AS source"),
                "direction {direction:?}: {q}"
            );
            assert!(
                q.contains("ORDER BY link.asserting_source ASC"),
                "direction {direction:?}: {q}"
            );
        }
    }

    #[test]
    fn emits_aggregate() {
        let ast = QueryAst {
            match_clause: MatchClause {
                optional: false,
                patterns: vec![PatternNode {
                    nodes: vec![NodePattern {
                        alias: "p".into(),
                        labels: vec!["Person".into()],
                    }],
                    relationships: vec![],
                }],
            },
            filters: vec![],
            not_exists: vec![],
            returns: vec![ReturnNode {
                expr: ReturnExpr::Aggregate {
                    func: AggregateFn::Count,
                    alias: "p".into(),
                    property: None,
                },
                alias: Some("total".into()),
            }],
            distinct: false,
            order_by: None,
            limit: None,
            skip: None,
        };

        let emitted = Cypher25Emitter.emit(&ast, &IndexMap::new()).unwrap();
        assert!(emitted.query.contains("count(p) AS total"));
    }

    /// Defense-in-depth: even if a hostile identifier somehow reaches the
    /// emitter (bypassing Intent validation), it must be backtick-quoted so
    /// spaces / comments / RETURN fragments cannot break out of the identifier.
    #[test]
    fn quotes_hostile_as_name_and_alias() {
        let hostile_as = "name` RETURN 1 //";
        let hostile_alias = "p} //";
        let ast = QueryAst {
            match_clause: MatchClause {
                optional: false,
                patterns: vec![PatternNode {
                    nodes: vec![NodePattern {
                        alias: hostile_alias.into(),
                        labels: vec!["Person".into()],
                    }],
                    relationships: vec![],
                }],
            },
            filters: vec![],
            not_exists: vec![],
            returns: vec![ReturnNode {
                expr: ReturnExpr::Property {
                    alias: hostile_alias.into(),
                    property: "name".into(),
                },
                alias: Some(hostile_as.into()),
            }],
            distinct: false,
            order_by: Some(crate::ast::OrderByNode {
                alias: hostile_as.into(),
                property: None,
                descending: false,
            }),
            limit: Some(1),
            skip: None,
        };

        let emitted = Cypher25Emitter.emit(&ast, &IndexMap::new()).unwrap();
        let q = &emitted.query;

        assert!(
            q.contains(&format!("({}:Person)", render_ident(hostile_alias))),
            "alias should be quoted: {q}"
        );
        assert!(
            q.contains(&format!("AS {}", render_ident(hostile_as))),
            "as_name should be quoted: {q}"
        );
        assert!(
            q.contains(&format!("ORDER BY {} ASC", render_ident(hostile_as))),
            "order_by should be quoted: {q}"
        );
        // Embedded backtick doubled inside the quoted as_name.
        assert!(q.contains("`name`` RETURN 1 //`"), "{q}");
        // Unquoted breakout must not appear (would inject a second RETURN clause).
        assert!(
            !q.contains("AS name` RETURN 1 //"),
            "unquoted hostile as_name leaked: {q}"
        );
    }

    #[test]
    fn render_ident_leaves_safe_names_unquoted() {
        assert_eq!(render_ident("supplier_name"), "supplier_name");
        assert_eq!(render_ident("p"), "p");
        assert_eq!(render_ident("a b"), "`a b`");
        assert_eq!(render_ident("x`y"), "`x``y`");
    }

    #[test]
    fn render_ident_matches_old_replace_formula() {
        let old_render_ident = |name: &str| {
            if is_safe_unquoted_ident(name) {
                name.to_string()
            } else {
                format!("`{}`", name.replace('`', "``"))
            }
        };

        let inputs = [
            "",
            "0",
            "9abc",
            "`",
            "``",
            "a`b",
            "`lead",
            "trail`",
            "日本語",
            "café`latte",
            "🚀",
            "🤖`v2",
            "safe_ident_1",
            "_leading_underscore",
        ];
        for input in inputs {
            assert_eq!(
                render_ident(input),
                old_render_ident(input),
                "mismatch for input {input:?}"
            );
        }
        assert_eq!(render_ident(""), "``");
        assert_eq!(render_ident("9abc"), "`9abc`");
        assert_eq!(render_ident("a`b"), "`a``b`");
        assert_eq!(render_ident("日本語"), "`日本語`");
        assert_eq!(render_ident("🚀"), "`🚀`");
    }

    #[test]
    fn render_filters_joins_all_ops_and_quotes_unsafe_idents() {
        let cases = [
            (FilterOp::Eq, "="),
            (FilterOp::Neq, "<>"),
            (FilterOp::Lt, "<"),
            (FilterOp::Lte, "<="),
            (FilterOp::Gt, ">"),
            (FilterOp::Gte, ">="),
            (FilterOp::In, "IN"),
            (FilterOp::Contains, "CONTAINS"),
        ];
        let filters: Vec<FilterNode> = cases
            .iter()
            .enumerate()
            .map(|(i, (op, _))| FilterNode {
                alias: if i == 0 {
                    "bad`alias ".into()
                } else {
                    "p".into()
                },
                property: if i == 1 {
                    "bad`prop}".into()
                } else {
                    "k".into()
                },
                op: *op,
                param_name: format!("param_{i}"),
            })
            .collect();

        let expected = filters
            .iter()
            .zip(cases.iter())
            .map(|(f, (_, op))| {
                format!(
                    "{}.{} {} ${}",
                    render_ident(&f.alias),
                    render_ident(&f.property),
                    op,
                    f.param_name
                )
            })
            .collect::<Vec<_>>()
            .join(" AND ");

        let actual = render_filters(&filters);
        assert_eq!(actual, expected);
        assert!(actual.contains("`bad``alias `.k = $param_0 AND p.`bad``prop}` <> $param_1"));
    }
}

#[cfg(kani)]
mod kani_proofs {
    use super::*;

    /// Verify `render_ident` invariants on a string of length 0..=2:
    /// - no panic
    /// - `is_safe_unquoted_ident` agrees with `validate::is_safe_cypher_ident`
    /// - safe identifiers remain unquoted and unchanged
    /// - unsafe identifiers are always backtick-quoted, every internal backtick
    ///   is doubled, and unescaping recovers the exact original input
    ///
    /// Called by `verify_render_ident_quoting_and_escaping` exhaustively over
    /// all ASCII strings of length 0..=2 (covering empty strings, leading
    /// digits, spaces, punctuation, and 1..=2 backticks).
    fn check_render_ident(s: &str) {
        let safe = crate::validate::is_safe_cypher_ident(s);
        assert!(is_safe_unquoted_ident(s) == safe);

        let rendered = render_ident(s);
        let out = rendered.as_bytes();
        let orig = s.as_bytes();

        if safe {
            assert!(out.len() == orig.len());
            if !out.is_empty() {
                let i: usize = kani::any();
                kani::assume(i < out.len());
                assert!(out[i] == orig[i]);
            }
        } else {
            assert!(out.len() >= 2);
            assert!(out[0] == b'`');
            assert!(out[out.len() - 1] == b'`');

            let inner = &out[1..out.len() - 1];
            match orig.len() {
                0 => {
                    assert!(inner.is_empty());
                }
                1 => {
                    if orig[0] == b'`' {
                        assert!(inner.len() == 2 && inner[0] == b'`' && inner[1] == b'`');
                    } else {
                        assert!(inner.len() == 1 && inner[0] == orig[0]);
                    }
                }
                2 => {
                    let b0 = orig[0];
                    let b1 = orig[1];
                    match (b0 == b'`', b1 == b'`') {
                        (false, false) => {
                            assert!(inner.len() == 2 && inner[0] == b0 && inner[1] == b1);
                        }
                        (true, false) => {
                            assert!(
                                inner.len() == 3
                                    && inner[0] == b'`'
                                    && inner[1] == b'`'
                                    && inner[2] == b1
                            );
                        }
                        (false, true) => {
                            assert!(
                                inner.len() == 3
                                    && inner[0] == b0
                                    && inner[1] == b'`'
                                    && inner[2] == b'`'
                            );
                        }
                        (true, true) => {
                            assert!(
                                inner.len() == 4
                                    && inner[0] == b'`'
                                    && inner[1] == b'`'
                                    && inner[2] == b'`'
                                    && inner[3] == b'`'
                            );
                        }
                    }
                }
                _ => unreachable!(),
            }
        }
    }

    #[kani::proof]
    #[kani::unwind(3)]
    fn verify_render_ident_quoting_and_escaping() {
        let buf: [u8; 2] = kani::any();
        let len: usize = kani::any();
        kani::assume(len <= 2);
        kani::assume(buf[0].is_ascii() && buf[1].is_ascii());
        let Ok(s) = std::str::from_utf8(&buf[..len]) else {
            unreachable!();
        };
        check_render_ident(s);
    }

    /// Exhaustively verify `render_filters` across all `FilterOp` variants:
    /// no panic, and the emitted clause has the exact shape
    /// `<alias>.<prop> <op> $<param_name>` using the supplied parameter name.
    #[kani::proof]
    #[kani::unwind(4)]
    fn verify_render_filters_binds_param_only() {
        let (op, expected_op) = match kani::any::<u8>() % 8 {
            0 => (crate::intent::FilterOp::Eq, "="),
            1 => (crate::intent::FilterOp::Neq, "<>"),
            2 => (crate::intent::FilterOp::Lt, "<"),
            3 => (crate::intent::FilterOp::Lte, "<="),
            4 => (crate::intent::FilterOp::Gt, ">"),
            5 => (crate::intent::FilterOp::Gte, ">="),
            6 => (crate::intent::FilterOp::In, "IN"),
            _ => (crate::intent::FilterOp::Contains, "CONTAINS"),
        };

        let filter = FilterNode {
            alias: String::from("p"),
            property: String::from("k"),
            op,
            param_name: String::from("param_0"),
        };

        let rendered = render_filters(&[filter]);
        let mut expected = String::with_capacity(32);
        expected.push_str("p.k ");
        expected.push_str(expected_op);
        expected.push_str(" $param_0");

        let r = rendered.as_bytes();
        let e = expected.as_bytes();
        assert!(r.len() == e.len());
        let idx: usize = kani::any();
        kani::assume(idx < r.len());
        assert!(r[idx] == e[idx]);
    }
}
