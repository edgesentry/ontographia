use crate::ast::{
    FilterNode, MatchClause, NodePattern, PatternNode, QueryAst, RelPattern, ReturnExpr,
    ReturnNode, SubPatternNode,
};
use crate::com::CanonicalOntology;
use crate::error::Result;
use crate::intent::{Intent, ReturnItem};

use super::params::param_name;
use super::validated::ValidatedIntent;

pub fn build_ast(_ontology: &CanonicalOntology, validated: &ValidatedIntent) -> Result<QueryAst> {
    Ok(build_ast_for_intent(&validated.intent))
}

pub(super) fn build_ast_for_intent(intent: &Intent) -> QueryAst {
    let mut patterns = vec![PatternNode {
        nodes: vec![NodePattern {
            alias: intent.start.alias.clone(),
            labels: vec![intent.start.class.clone()],
        }],
        relationships: Vec::new(),
    }];

    for step in &intent.traverse {
        let relationship = RelPattern {
            alias: step.alias.clone(),
            rel_type: step.relationship.clone(),
            direction: step.direction,
            min_hops: step.min_hops,
            max_hops: step.max_hops,
        };
        let target = NodePattern {
            alias: step.to.alias.clone(),
            labels: vec![step.to.class.clone()],
        };
        let tail_alias = patterns
            .last()
            .and_then(|pattern| pattern.nodes.last())
            .map(|node| node.alias.as_str());
        let continues_chain = step
            .from
            .as_deref()
            .is_none_or(|from| Some(from) == tail_alias);

        if continues_chain {
            let current = patterns.last_mut().expect("the start pattern exists");
            current.relationships.push(relationship);
            current.nodes.push(target);
        } else {
            let from = step
                .from
                .as_deref()
                .expect("a non-continuing step names a from alias");
            patterns.push(PatternNode {
                nodes: vec![
                    NodePattern {
                        alias: from.to_string(),
                        labels: vec![],
                    },
                    target,
                ],
                relationships: vec![relationship],
            });
        }
    }

    let filters: Vec<FilterNode> = intent
        .filter
        .iter()
        .enumerate()
        .map(|(i, f)| FilterNode {
            alias: f.alias.clone(),
            property: f.property.clone(),
            op: f.op,
            param_name: param_name(i),
        })
        .collect();

    // Sub-pattern parameter numbers continue after the main filters, in
    // Intent order. A correlated alias is bound in the main pattern, so its
    // node pattern is emitted without a label.
    let mut param_index = intent.filter.len();
    let not_exists: Vec<SubPatternNode> = intent
        .not_exists
        .iter()
        .map(|sub| {
            let node_for = |node: &crate::intent::NodeRef| NodePattern {
                alias: node.alias.clone(),
                labels: if intent.start.alias.as_str() == node.alias
                    || intent.traverse.iter().any(|s| s.to.alias == node.alias)
                {
                    vec![]
                } else {
                    vec![node.class.clone()]
                },
            };

            let mut nodes = vec![node_for(&sub.start)];
            let mut relationships = Vec::new();
            for step in &sub.traverse {
                relationships.push(RelPattern {
                    alias: None,
                    rel_type: step.relationship.clone(),
                    direction: step.direction,
                    min_hops: step.min_hops,
                    max_hops: step.max_hops,
                });
                nodes.push(node_for(&step.to));
            }

            let filters: Vec<FilterNode> = sub
                .filter
                .iter()
                .map(|f| {
                    let node = FilterNode {
                        alias: f.alias.clone(),
                        property: f.property.clone(),
                        op: f.op,
                        param_name: param_name(param_index),
                    };
                    param_index += 1;
                    node
                })
                .collect();

            SubPatternNode {
                pattern: PatternNode {
                    nodes,
                    relationships,
                },
                filters,
            }
        })
        .collect();

    let returns: Vec<ReturnNode> = intent.r#return.iter().map(map_return_item).collect();

    let order_by = intent.order_by.as_ref().map(|o| crate::ast::OrderByNode {
        alias: o.alias.clone(),
        property: o.property.clone(),
        descending: o.descending,
    });

    QueryAst {
        match_clause: MatchClause {
            optional: intent.optional,
            patterns,
        },
        filters,
        not_exists,
        returns,
        distinct: intent.distinct,
        order_by,
        limit: intent.limit,
        skip: intent.skip,
    }
}

fn map_return_item(item: &ReturnItem) -> ReturnNode {
    let expr = if let Some(agg) = item.aggregate {
        ReturnExpr::Aggregate {
            func: agg,
            alias: item.alias.clone(),
            property: item.property.clone(),
        }
    } else if let Some(prop) = &item.property {
        ReturnExpr::Property {
            alias: item.alias.clone(),
            property: prop.clone(),
        }
    } else {
        ReturnExpr::Node {
            alias: item.alias.clone(),
        }
    };

    ReturnNode {
        expr,
        alias: item.as_name.clone(),
    }
}
