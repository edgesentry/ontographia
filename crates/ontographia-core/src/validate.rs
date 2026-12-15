use crate::ast::{
    FilterNode, MatchClause, NodePattern, PatternNode, QueryAst, RelPattern, ReturnExpr,
    ReturnNode, SubPatternNode,
};
use crate::com::CanonicalOntology;
use crate::error::{OntographiaError, Result};
use crate::intent::{Intent, ReturnItem, TraverseStep};
use indexmap::IndexMap;

/// Machine-readable error code emitted when a return item projects a whole node
/// alias without naming a scalar property (except `aggregate: "count"`).
pub const ERR_WHOLE_NODE_RETURN: &str = "whole_node_return";

/// Cypher unquoted identifiers interpolated from Intent (`alias`, `as_name`, …).
/// Reject anything outside this grammar so hostile fragments cannot break out of
/// identifier positions in emitted Cypher.
pub fn is_safe_cypher_ident(name: &str) -> bool {
    let mut chars = name.chars();
    match chars.next() {
        Some(c) if c.is_ascii_alphabetic() || c == '_' => {}
        _ => return false,
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn require_safe_ident(field: &str, name: &str) -> Result<()> {
    if is_safe_cypher_ident(name) {
        Ok(())
    } else {
        Err(OntographiaError::Validation(format!(
            "invalid Cypher identifier in {field}: {name:?} \
             (must match ^[A-Za-z_][A-Za-z0-9_]*$)"
        )))
    }
}

/// An [`Intent`] that passed [`validate_intent`], plus its bound parameters.
///
/// The fields are private, so the only way to obtain a value outside this
/// module is a successful [`validate_intent`] call. [`build_ast`] can therefore
/// rely on the validation invariants (known classes, relationships and
/// properties, safe identifiers) without re-checking them.
///
/// A struct literal does not compile outside the crate:
///
/// ```compile_fail,E0451
/// use indexmap::IndexMap;
/// use ontographia_core::validate::ValidatedIntent;
///
/// fn forge(intent: ontographia_core::Intent) -> ValidatedIntent {
///     ValidatedIntent { intent, params: IndexMap::new() }
/// }
/// ```
///
/// Neither does mutating the validated Intent in place:
///
/// ```compile_fail,E0616
/// use ontographia_core::validate::ValidatedIntent;
///
/// fn tamper(validated: &mut ValidatedIntent) {
///     validated.intent.start.alias = "r) DETACH DELETE r //".into();
/// }
/// ```
#[derive(Debug, Clone)]
pub struct ValidatedIntent {
    intent: Intent,
    params: IndexMap<String, serde_json::Value>,
}

impl ValidatedIntent {
    /// The validated Intent.
    pub fn intent(&self) -> &Intent {
        &self.intent
    }

    /// Filter literals bound as `param_0`, `param_1`, ... in Intent order.
    pub fn params(&self) -> &IndexMap<String, serde_json::Value> {
        &self.params
    }
}

fn param_name(mut index: usize) -> String {
    let mut digits = [0u8; 20];
    let mut len = 0;
    loop {
        digits[len] = b'0' + (index % 10) as u8;
        len += 1;
        index /= 10;
        if index == 0 {
            break;
        }
    }
    let mut s = String::with_capacity(6 + len);
    s.push_str("param_");
    while len > 0 {
        len -= 1;
        s.push(digits[len] as char);
    }
    s
}

fn bind_filter_params_entries(intent: &Intent) -> Vec<(String, &serde_json::Value)> {
    let mut entries = Vec::with_capacity(
        intent.filter.len()
            + intent
                .not_exists
                .iter()
                .map(|sub| sub.filter.len())
                .sum::<usize>(),
    );
    let mut param_index = 0usize;
    for f in &intent.filter {
        entries.push((param_name(param_index), &f.value));
        param_index += 1;
    }
    for sub in &intent.not_exists {
        for f in &sub.filter {
            entries.push((param_name(param_index), &f.value));
            param_index += 1;
        }
    }
    entries
}

pub fn build_ast(_ontology: &CanonicalOntology, validated: &ValidatedIntent) -> Result<QueryAst> {
    Ok(build_ast_for_intent(&validated.intent))
}

fn build_ast_for_intent(intent: &Intent) -> QueryAst {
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

/// Validate one relationship hop: the relationship exists, it originates from
/// `prev_class`, the target class exists, and it accepts the target class.
///
/// Shared by the main pattern and `not_exists` sub-patterns so both keep the
/// same `direction` behaviour.
fn class_matches(ontology: &CanonicalOntology, actual: &str, expected: &str) -> bool {
    ontology.is_subclass_of(actual, expected) || actual == expected
}

fn validate_traverse_step(
    ontology: &CanonicalOntology,
    step: &TraverseStep,
    prev_class: &str,
) -> Result<()> {
    use crate::intent::Direction;

    let rel = ontology
        .resolve_relationship(&step.relationship)
        .ok_or_else(|| {
            OntographiaError::Validation(format!("unknown relationship: {}", step.relationship))
        })?;

    if ontology.resolve_class(&step.to.class).is_none() {
        return Err(OntographiaError::Validation(format!(
            "unknown class: {}",
            step.to.class
        )));
    }

    let out_ok = rel
        .from_class
        .as_ref()
        .is_none_or(|from| class_matches(ontology, prev_class, from))
        && rel
            .to_class
            .as_ref()
            .is_none_or(|to| class_matches(ontology, &step.to.class, to));
    let in_ok = rel
        .to_class
        .as_ref()
        .is_none_or(|to| class_matches(ontology, prev_class, to))
        && rel
            .from_class
            .as_ref()
            .is_none_or(|from| class_matches(ontology, &step.to.class, from));

    let allowed = match step.direction {
        Direction::Out => out_ok,
        Direction::In => in_ok,
        Direction::Both => out_ok || in_ok,
    };
    if !allowed {
        let from = rel.from_class.as_deref().unwrap_or("(any)");
        let to = rel.to_class.as_deref().unwrap_or("(any)");
        return Err(OntographiaError::Validation(format!(
            "relationship '{}' cannot start from class '{}' with direction '{}'; \
             outbound (out) hops require current class at from_class '{from}', \
             inbound (in) hops at to_class '{to}' (both allows either end when unambiguous)",
            step.relationship,
            prev_class,
            step.direction.as_str(),
        )));
    }
    Ok(())
}

pub fn validate_intent(ontology: &CanonicalOntology, intent: Intent) -> Result<ValidatedIntent> {
    if intent.optional && !intent.not_exists.is_empty() {
        return Err(OntographiaError::Validation(
            "optional: true cannot be combined with not_exists".into(),
        ));
    }

    if ontology.resolve_class(&intent.start.class).is_none() {
        return Err(OntographiaError::Validation(format!(
            "unknown class: {}",
            intent.start.class
        )));
    }

    require_safe_ident("start.alias", &intent.start.alias)?;

    let mut aliases = vec![intent.start.alias.clone()];
    let mut class_by_alias = vec![(intent.start.alias.clone(), intent.start.class.clone())];
    let mut prev_class = intent.start.class.clone();

    // Every node alias of the main pattern, collected up front so a
    // relationship alias can be checked against later steps too.
    let main_node_aliases: Vec<String> = std::iter::once(intent.start.alias.clone())
        .chain(intent.traverse.iter().map(|s| s.to.alias.clone()))
        .collect();
    // Aliases bound inside not_exists sub-patterns: they share the main
    // pattern's namespace, and are also used to explain why a sub-pattern-only
    // alias cannot be used in the main filter / return / order_by (correlated
    // aliases are already part of `aliases`).
    let sub_aliases: Vec<String> = intent
        .not_exists
        .iter()
        .flat_map(|sub| {
            std::iter::once(sub.start.alias.clone())
                .chain(sub.traverse.iter().map(|step| step.to.alias.clone()))
        })
        .collect();

    // Relationship variables (`traverse[].alias`) → relationship name.
    let mut rel_aliases: Vec<(String, String)> = Vec::new();

    for (i, step) in intent.traverse.iter().enumerate() {
        require_safe_ident("traverse.to.alias", &step.to.alias)?;
        if aliases.contains(&step.to.alias) || rel_aliases.iter().any(|(a, _)| a == &step.to.alias)
        {
            return Err(OntographiaError::Validation(format!(
                "duplicate alias: {}",
                step.to.alias
            )));
        }

        let origin_class = match &step.from {
            None => prev_class.clone(),
            Some(from) => {
                require_safe_ident("traverse.from", from)?;
                class_by_alias
                    .iter()
                    .find(|(alias, _)| alias == from)
                    .map(|(_, class)| class.clone())
                    .ok_or_else(|| {
                        OntographiaError::Validation(format!(
                            "traverse[{i}].from '{from}' is not a bound node alias; it must name \
                             start.alias or an earlier traverse[].to.alias"
                        ))
                    })?
            }
        };

        aliases.push(step.to.alias.clone());
        class_by_alias.push((step.to.alias.clone(), step.to.class.clone()));

        if let Some(rel_alias) = &step.alias {
            require_safe_ident("traverse.alias", rel_alias)?;
            if main_node_aliases.contains(rel_alias)
                || sub_aliases.contains(rel_alias)
                || rel_aliases.iter().any(|(a, _)| a == rel_alias)
            {
                return Err(OntographiaError::Validation(format!(
                    "duplicate alias: {}",
                    rel_alias
                )));
            }
            let single_hop = matches!(
                (step.min_hops, step.max_hops),
                (None, None) | (Some(1), Some(1))
            );
            if !single_hop {
                return Err(OntographiaError::Validation(format!(
                    "relationship alias '{}' needs a single-hop step (omit min_hops and \
                     max_hops, or set both to 1)",
                    rel_alias
                )));
            }
            rel_aliases.push((rel_alias.clone(), step.relationship.clone()));
        }

        validate_traverse_step(ontology, step, &origin_class)?;
        prev_class = step.to.class.clone();
    }

    for f in &intent.filter {
        require_safe_ident("filter.alias", &f.alias)?;
        require_safe_ident("filter.property", &f.property)?;
        let rel_name = rel_alias_relationship(&rel_aliases, &f.alias);
        if !aliases.contains(&f.alias) && rel_name.is_none() {
            if sub_aliases.contains(&f.alias) {
                return Err(OntographiaError::Validation(format!(
                    "filter alias '{}' is only bound inside not_exists",
                    f.alias
                )));
            }
            return Err(OntographiaError::Validation(format!(
                "filter alias not in pattern: {}",
                f.alias
            )));
        }
        if let Some(rel) = rel_name {
            ontology
                .resolve_relationship_property(rel, &f.property)
                .ok_or_else(|| {
                    OntographiaError::Validation(format!(
                        "unknown property '{}' on relationship '{}'",
                        f.property, rel
                    ))
                })?;
        } else {
            let class = find_class_for_alias(&intent, &f.alias)?;
            ontology
                .resolve_property(&class, &f.property)
                .ok_or_else(|| {
                    OntographiaError::Validation(format!(
                        "unknown property '{}' on class '{}'",
                        f.property, class
                    ))
                })?;
        }
    }

    // New aliases introduced by sub-patterns, across the whole Intent.
    let mut new_sub_aliases: Vec<String> = Vec::new();

    for (i, sub) in intent.not_exists.iter().enumerate() {
        if sub.traverse.is_empty() {
            return Err(OntographiaError::Validation(format!(
                "not_exists[{i}]: sub-pattern must have at least one traverse step"
            )));
        }

        let mut local_aliases: Vec<String> = Vec::new();
        let mut class_by_alias: Vec<(String, String)> = Vec::new();
        let mut entry_correlated = 0usize;

        let mut bind = |node: &crate::intent::NodeRef| -> Result<()> {
            if local_aliases.contains(&node.alias) {
                return Err(OntographiaError::Validation(format!(
                    "not_exists[{i}]: duplicate alias: {}",
                    node.alias
                )));
            }
            if aliases.contains(&node.alias) {
                // Correlation: the sub-pattern reuses a main-pattern alias and
                // must declare the same class.
                entry_correlated += 1;
                let main_class = find_class_for_alias(&intent, &node.alias)?;
                if main_class != node.class {
                    return Err(OntographiaError::Validation(format!(
                        "not_exists[{i}]: correlated alias '{}' is bound to class '{}' in the \
                         main pattern but declared as '{}'",
                        node.alias, main_class, node.class
                    )));
                }
            } else {
                if new_sub_aliases.contains(&node.alias) {
                    return Err(OntographiaError::Validation(format!(
                        "not_exists[{i}]: duplicate alias: {}",
                        node.alias
                    )));
                }
                new_sub_aliases.push(node.alias.clone());
            }
            local_aliases.push(node.alias.clone());
            class_by_alias.push((node.alias.clone(), node.class.clone()));
            Ok(())
        };

        require_safe_ident(&format!("not_exists[{i}].start.alias"), &sub.start.alias)?;
        if ontology.resolve_class(&sub.start.class).is_none() {
            return Err(OntographiaError::Validation(format!(
                "unknown class: {}",
                sub.start.class
            )));
        }
        bind(&sub.start)?;

        let mut sub_prev_class = sub.start.class.clone();
        for step in &sub.traverse {
            if step.from.is_some() {
                return Err(OntographiaError::Validation(format!(
                    "not_exists[{i}]: traverse.from is not supported inside not_exists"
                )));
            }
            if step.alias.is_some() {
                return Err(OntographiaError::Validation(format!(
                    "not_exists[{i}]: relationship alias is not supported in a sub-pattern"
                )));
            }
            require_safe_ident(
                &format!("not_exists[{i}].traverse.to.alias"),
                &step.to.alias,
            )?;
            if ontology.resolve_class(&step.to.class).is_none() {
                return Err(OntographiaError::Validation(format!(
                    "unknown class: {}",
                    step.to.class
                )));
            }
            bind(&step.to)?;
            validate_traverse_step(ontology, step, &sub_prev_class)?;
            sub_prev_class = step.to.class.clone();
        }

        if entry_correlated == 0 {
            return Err(OntographiaError::Validation(format!(
                "not_exists[{i}]: no correlated alias (a sub-pattern must reuse at least one \
                 alias bound in the main pattern)"
            )));
        }

        for f in &sub.filter {
            require_safe_ident(&format!("not_exists[{i}].filter.alias"), &f.alias)?;
            require_safe_ident(&format!("not_exists[{i}].filter.property"), &f.property)?;
            let class = class_by_alias
                .iter()
                .find(|(alias, _)| alias == &f.alias)
                .map(|(_, class)| class.clone())
                .ok_or_else(|| {
                    OntographiaError::Validation(format!(
                        "not_exists[{i}]: filter alias not in sub-pattern: {}",
                        f.alias
                    ))
                })?;
            ontology
                .resolve_property(&class, &f.property)
                .ok_or_else(|| {
                    OntographiaError::Validation(format!(
                        "unknown property '{}' on class '{}'",
                        f.property, class
                    ))
                })?;
        }
    }

    if intent.r#return.is_empty() {
        return Err(OntographiaError::Validation(
            "return clause must not be empty".into(),
        ));
    }

    let mut projected_as_names = Vec::new();
    for r in &intent.r#return {
        require_safe_ident("return.alias", &r.alias)?;
        if let Some(prop) = &r.property {
            require_safe_ident("return.property", prop)?;
        }
        if let Some(as_name) = &r.as_name {
            require_safe_ident("return.as_name", as_name)?;
            projected_as_names.push(as_name.clone());
        }
        let rel_name = rel_alias_relationship(&rel_aliases, &r.alias);
        if !aliases.contains(&r.alias) && rel_name.is_none() {
            if sub_aliases.contains(&r.alias) {
                return Err(OntographiaError::Validation(format!(
                    "return alias '{}' is only bound inside not_exists",
                    r.alias
                )));
            }
            return Err(OntographiaError::Validation(format!(
                "return alias not in pattern: {}",
                r.alias
            )));
        }
        if let Some(rel) = rel_name {
            // A relationship alias must project one of the relationship's
            // properties; the relationship itself is not a return value.
            let Some(prop) = &r.property else {
                return Err(OntographiaError::Validation(format!(
                    "return alias '{}' is a relationship alias and needs a property",
                    r.alias
                )));
            };
            ontology
                .resolve_relationship_property(rel, prop)
                .ok_or_else(|| {
                    OntographiaError::Validation(format!(
                        "unknown property '{}' on relationship '{}'",
                        prop, rel
                    ))
                })?;
        } else if let Some(prop) = &r.property {
            let class = find_class_for_alias(&intent, &r.alias)?;
            ontology.resolve_property(&class, prop).ok_or_else(|| {
                OntographiaError::Validation(format!(
                    "unknown property '{}' on class '{}'",
                    prop, class
                ))
            })?;
        } else if !matches!(r.aggregate, Some(crate::intent::AggregateFn::Count)) {
            return Err(OntographiaError::Validation(format!(
                "{ERR_WHOLE_NODE_RETURN}: return alias '{}' is a node alias and needs a property",
                r.alias
            )));
        }
    }

    if let Some(order) = &intent.order_by {
        require_safe_ident("order_by.alias", &order.alias)?;
        if let Some(prop) = &order.property {
            require_safe_ident("order_by.property", prop)?;
        }

        let order_by_as_name = projected_as_names.iter().any(|a| a == &order.alias);
        let order_by_pattern = aliases.contains(&order.alias);

        if order_by_as_name {
            // ORDER BY projected AS name — no property path.
            if order.property.is_some() {
                return Err(OntographiaError::Validation(format!(
                    "order_by.property must be omitted when ordering by projected as_name '{}'",
                    order.alias
                )));
            }
        } else if order_by_pattern {
            // Must reference a returned pattern alias (projected).
            let in_return = intent.r#return.iter().any(|r| r.alias == order.alias);
            if !in_return {
                return Err(OntographiaError::Validation(format!(
                    "order_by alias '{}' is not projected in return",
                    order.alias
                )));
            }
            if let Some(prop) = &order.property {
                let class = find_class_for_alias(&intent, &order.alias)?;
                ontology.resolve_property(&class, prop).ok_or_else(|| {
                    OntographiaError::Validation(format!(
                        "unknown property '{}' on class '{}' in order_by",
                        prop, class
                    ))
                })?;
            }
        } else if let Some(rel) = rel_alias_relationship(&rel_aliases, &order.alias) {
            // Same rule as node aliases: must be projected in return, and the
            // relationship itself is not orderable — one of its properties is.
            let in_return = intent.r#return.iter().any(|r| r.alias == order.alias);
            if !in_return {
                return Err(OntographiaError::Validation(format!(
                    "order_by alias '{}' is not projected in return",
                    order.alias
                )));
            }
            let Some(prop) = &order.property else {
                return Err(OntographiaError::Validation(format!(
                    "order_by alias '{}' is a relationship alias and needs a property",
                    order.alias
                )));
            };
            ontology
                .resolve_relationship_property(rel, prop)
                .ok_or_else(|| {
                    OntographiaError::Validation(format!(
                        "unknown property '{}' on relationship '{}' in order_by",
                        prop, rel
                    ))
                })?;
        } else if sub_aliases.contains(&order.alias) {
            return Err(OntographiaError::Validation(format!(
                "order_by alias '{}' is only bound inside not_exists",
                order.alias
            )));
        } else {
            return Err(OntographiaError::Validation(format!(
                "order_by alias '{}' is not a pattern alias or projected as_name",
                order.alias
            )));
        }
        // Direction is a boolean on Intent (`descending` → ASC/DESC only); no
        // free-form direction string is accepted by the schema.
    }

    // Main filters first (`param_0..param_{n-1}`), then every sub-pattern's
    // filters in Intent order, continuing the same counter.
    let params: IndexMap<String, serde_json::Value> = bind_filter_params_entries(&intent)
        .into_iter()
        .map(|(k, v)| (k, v.clone()))
        .collect();

    Ok(ValidatedIntent { intent, params })
}

fn find_class_for_alias(intent: &Intent, alias: &str) -> Result<String> {
    if intent.start.alias == alias {
        return Ok(intent.start.class.clone());
    }
    for step in &intent.traverse {
        if step.to.alias == alias {
            return Ok(step.to.class.clone());
        }
    }
    Err(OntographiaError::Validation(format!(
        "alias not found: {}",
        alias
    )))
}

/// The relationship name a main-pattern relationship alias is bound to, or
/// `None` when `alias` is not a relationship variable.
fn rel_alias_relationship<'a>(rel_aliases: &'a [(String, String)], alias: &str) -> Option<&'a str> {
    rel_aliases
        .iter()
        .find(|(a, _)| a == alias)
        .map(|(_, rel)| rel.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::com::{CanonicalOntology, ClassDef, Datatype, PropertyDef, RelDef, RelPropertyDef};
    use crate::emit::{Cypher25Emitter, QueryEmitter};
    use crate::intent::{
        Direction, FilterExpr, FilterOp, NodeRef, OrderBy, ReturnItem, SubPattern, TraverseStep,
    };

    fn sample_ontology() -> CanonicalOntology {
        CanonicalOntology {
            classes: vec![ClassDef {
                name: "Person".into(),
                iri: None,
                super_classes: vec![],
                description: None,
            }],
            relationships: vec![RelDef {
                name: "knows".into(),
                iri: None,
                from_class: Some("Person".into()),
                to_class: Some("Person".into()),
                direction: crate::com::RelDirection::Out,
                properties: vec![],
            }],
            properties: vec![
                PropertyDef {
                    name: "name".into(),
                    iri: None,
                    owner_class: "Person".into(),
                    datatype: Datatype::String,
                    required: true,
                    unique: false,
                    identifier: false,
                },
                PropertyDef {
                    name: "age".into(),
                    iri: None,
                    owner_class: "Person".into(),
                    datatype: Datatype::Integer,
                    required: false,
                    unique: false,
                    identifier: false,
                },
            ],
            constraints: vec![],
            namespaces: indexmap::IndexMap::new(),
            source: Default::default(),
        }
    }

    fn sample_intent() -> Intent {
        Intent {
            start: NodeRef {
                class: "Person".into(),
                alias: "p".into(),
            },
            traverse: vec![TraverseStep {
                relationship: "knows".into(),
                direction: Direction::Out,
                from: None,
                to: NodeRef {
                    class: "Person".into(),
                    alias: "friend".into(),
                },
                alias: None,
                min_hops: None,
                max_hops: None,
            }],
            filter: vec![FilterExpr {
                alias: "p".into(),
                property: "age".into(),
                op: FilterOp::Gte,
                value: serde_json::json!(30),
            }],
            not_exists: vec![],
            r#return: vec![ReturnItem {
                alias: "friend".into(),
                property: Some("name".into()),
                aggregate: None,
                as_name: Some("name".into()),
            }],
            order_by: None,
            limit: Some(10),
            skip: None,
            optional: false,
            distinct: false,
        }
    }

    fn part_usage_ontology() -> CanonicalOntology {
        CanonicalOntology {
            classes: vec![
                ClassDef {
                    name: "Part".into(),
                    iri: None,
                    super_classes: vec![],
                    description: None,
                },
                ClassDef {
                    name: "Usage".into(),
                    iri: None,
                    super_classes: vec![],
                    description: None,
                },
            ],
            relationships: vec![
                RelDef {
                    name: "USES_ITEM".into(),
                    iri: None,
                    from_class: Some("Usage".into()),
                    to_class: Some("Part".into()),
                    direction: crate::com::RelDirection::Out,
                    properties: vec![],
                },
                // Reverse hop used only to test a correlated alias at the
                // start of a sub-pattern without relying on inbound traversal.
                RelDef {
                    name: "HAS_USAGE".into(),
                    iri: None,
                    from_class: Some("Part".into()),
                    to_class: Some("Usage".into()),
                    direction: crate::com::RelDirection::Out,
                    properties: vec![],
                },
            ],
            properties: vec![
                PropertyDef {
                    name: "name".into(),
                    iri: None,
                    owner_class: "Part".into(),
                    datatype: Datatype::String,
                    required: false,
                    unique: false,
                    identifier: false,
                },
                PropertyDef {
                    name: "category_slug".into(),
                    iri: None,
                    owner_class: "Part".into(),
                    datatype: Datatype::String,
                    required: false,
                    unique: false,
                    identifier: false,
                },
                PropertyDef {
                    name: "match_method".into(),
                    iri: None,
                    owner_class: "Usage".into(),
                    datatype: Datatype::String,
                    required: false,
                    unique: false,
                    identifier: false,
                },
            ],
            constraints: vec![],
            namespaces: indexmap::IndexMap::new(),
            source: Default::default(),
        }
    }

    /// Issue #190 fixture: `uses` carries `asserting_source` / `retrieved_at`,
    /// so a traversed relationship has properties of its own.
    fn link_evidence_ontology() -> CanonicalOntology {
        CanonicalOntology {
            classes: vec![
                ClassDef {
                    name: "Dataset".into(),
                    iri: None,
                    super_classes: vec![],
                    description: None,
                },
                ClassDef {
                    name: "Robot".into(),
                    iri: None,
                    super_classes: vec![],
                    description: None,
                },
            ],
            relationships: vec![RelDef {
                name: "uses".into(),
                iri: None,
                from_class: Some("Dataset".into()),
                to_class: Some("Robot".into()),
                direction: crate::com::RelDirection::Out,
                properties: vec![
                    RelPropertyDef {
                        name: "asserting_source".into(),
                        iri: None,
                        datatype: Datatype::Iri,
                        required: true,
                    },
                    RelPropertyDef {
                        name: "retrieved_at".into(),
                        iri: None,
                        datatype: Datatype::DateTime,
                        required: false,
                    },
                ],
            }],
            properties: vec![
                PropertyDef {
                    name: "id".into(),
                    iri: None,
                    owner_class: "Dataset".into(),
                    datatype: Datatype::String,
                    required: false,
                    unique: false,
                    identifier: false,
                },
                PropertyDef {
                    name: "label".into(),
                    iri: None,
                    owner_class: "Dataset".into(),
                    datatype: Datatype::String,
                    required: false,
                    unique: false,
                    identifier: false,
                },
                PropertyDef {
                    name: "id".into(),
                    iri: None,
                    owner_class: "Robot".into(),
                    datatype: Datatype::String,
                    required: false,
                    unique: false,
                    identifier: false,
                },
                PropertyDef {
                    name: "label".into(),
                    iri: None,
                    owner_class: "Robot".into(),
                    datatype: Datatype::String,
                    required: false,
                    unique: false,
                    identifier: false,
                },
            ],
            constraints: vec![],
            namespaces: indexmap::IndexMap::new(),
            source: Default::default(),
        }
    }

    /// The Intent behind `examples/link_evidence_intent.json`: which datasets
    /// link to robot `so101`, and which source URL asserts each link.
    fn link_evidence_intent() -> Intent {
        Intent {
            start: node("Dataset", "d"),
            traverse: vec![step_with_alias(
                "uses",
                Direction::Out,
                node("Robot", "robot"),
                "link",
            )],
            filter: vec![filter("robot", "id", serde_json::json!("so101"))],
            not_exists: vec![],
            r#return: vec![
                ReturnItem {
                    alias: "d".into(),
                    property: Some("id".into()),
                    aggregate: None,
                    as_name: Some("dataset".into()),
                },
                ReturnItem {
                    alias: "link".into(),
                    property: Some("asserting_source".into()),
                    aggregate: None,
                    as_name: Some("source".into()),
                },
            ],
            order_by: Some(OrderBy {
                alias: "link".into(),
                property: Some("asserting_source".into()),
                descending: false,
            }),
            limit: None,
            skip: None,
            optional: false,
            distinct: false,
        }
    }

    fn node(class: &str, alias: &str) -> NodeRef {
        NodeRef {
            class: class.into(),
            alias: alias.into(),
        }
    }

    fn filter(alias: &str, property: &str, value: serde_json::Value) -> FilterExpr {
        FilterExpr {
            alias: alias.into(),
            property: property.into(),
            op: FilterOp::Eq,
            value,
        }
    }

    fn step(relationship: &str, direction: Direction, to: NodeRef) -> TraverseStep {
        TraverseStep {
            relationship: relationship.into(),
            direction,
            from: None,
            to,
            alias: None,
            min_hops: None,
            max_hops: None,
        }
    }

    fn step_with_alias(
        relationship: &str,
        direction: Direction,
        to: NodeRef,
        alias: &str,
    ) -> TraverseStep {
        TraverseStep {
            alias: Some(alias.into()),
            ..step(relationship, direction, to)
        }
    }

    fn usage_not_exists(start: NodeRef, to: NodeRef) -> SubPattern {
        SubPattern {
            start,
            traverse: vec![step("USES_ITEM", Direction::Out, to)],
            filter: vec![filter("u", "match_method", serde_json::json!("exact"))],
        }
    }

    /// The Intent from the issue text.
    fn not_exists_intent() -> Intent {
        Intent {
            start: node("Part", "part"),
            traverse: vec![],
            filter: vec![filter(
                "part",
                "category_slug",
                serde_json::json!("fasteners-and-hardware"),
            )],
            not_exists: vec![usage_not_exists(node("Usage", "u"), node("Part", "part"))],
            r#return: vec![ReturnItem {
                alias: "part".into(),
                property: Some("name".into()),
                aggregate: None,
                as_name: Some("part".into()),
            }],
            order_by: None,
            limit: Some(200),
            skip: None,
            optional: false,
            distinct: false,
        }
    }

    fn emit(intent: Intent, dialect: crate::emit::Dialect) -> crate::ast::EmittedQuery {
        let ontology = part_usage_ontology();
        let validated = validate_intent(&ontology, intent).expect("validate");
        let ast = build_ast(&ontology, &validated).unwrap();
        crate::emit::emit_query(dialect, &ast, &validated.params).unwrap()
    }

    #[test]
    fn not_exists_emits_exact_cypher25() {
        let emitted = emit(not_exists_intent(), crate::emit::Dialect::Cypher25);
        assert_eq!(
            emitted.query,
            "CYPHER 25\n\
             MATCH (part:Part)\n\
             FILTER part.category_slug = $param_0 AND NOT EXISTS { MATCH (u:Usage)-[:USES_ITEM]->(part) FILTER u.match_method = $param_1 }\n\
             RETURN part.name AS part\n\
             LIMIT 200"
        );
        assert_eq!(
            emitted.params.get("param_0"),
            Some(&serde_json::json!("fasteners-and-hardware"))
        );
        assert_eq!(
            emitted.params.get("param_1"),
            Some(&serde_json::json!("exact"))
        );
    }

    #[test]
    fn not_exists_emits_cypher5_with_inner_where() {
        let emitted = emit(not_exists_intent(), crate::emit::Dialect::Cypher5);
        assert_eq!(
            emitted.query,
            "CYPHER 5\n\
             MATCH (part:Part)\n\
             WHERE part.category_slug = $param_0 AND NOT EXISTS { MATCH (u:Usage)-[:USES_ITEM]->(part) WHERE u.match_method = $param_1 }\n\
             RETURN part.name AS part\n\
             LIMIT 200"
        );
        assert!(!emitted.query.contains("FILTER"), "{}", emitted.query);
    }

    #[test]
    fn not_exists_without_main_filters_emits_filter_not_exists() {
        let mut intent = not_exists_intent();
        intent.filter.clear();
        let emitted = emit(intent, crate::emit::Dialect::Cypher25);
        assert!(
            emitted.query.contains(
                "FILTER NOT EXISTS { MATCH (u:Usage)-[:USES_ITEM]->(part) FILTER u.match_method = $param_0 }"
            ),
            "{}",
            emitted.query
        );
        // Sub-pattern numbering starts at param_0 when there are no main filters.
        assert_eq!(
            emitted.params.keys().cloned().collect::<Vec<_>>(),
            vec!["param_0".to_string()]
        );
    }

    #[test]
    fn not_exists_sub_pattern_without_filter_omits_inner_filter() {
        let mut intent = not_exists_intent();
        intent.not_exists[0].filter.clear();
        let emitted = emit(intent, crate::emit::Dialect::Cypher25);
        assert!(
            emitted.query.contains(
                "FILTER part.category_slug = $param_0 AND NOT EXISTS { MATCH (u:Usage)-[:USES_ITEM]->(part) }"
            ),
            "{}",
            emitted.query
        );
        assert!(!emitted.query.contains("$param_1"), "{}", emitted.query);
    }

    #[test]
    fn not_exists_two_entries_number_params_in_intent_order() {
        let mut intent = not_exists_intent();
        intent.not_exists.push(SubPattern {
            start: node("Usage", "u2"),
            traverse: vec![step("USES_ITEM", Direction::Out, node("Part", "part"))],
            filter: vec![filter("u2", "match_method", serde_json::json!("fuzzy"))],
        });
        let emitted = emit(intent.clone(), crate::emit::Dialect::Cypher25);
        assert!(
            emitted.query.contains(
                "NOT EXISTS { MATCH (u:Usage)-[:USES_ITEM]->(part) FILTER u.match_method = $param_1 } AND NOT EXISTS { MATCH (u2:Usage)-[:USES_ITEM]->(part) FILTER u2.match_method = $param_2 }"
            ),
            "{}",
            emitted.query
        );
        assert_eq!(
            emitted.params.keys().cloned().collect::<Vec<_>>(),
            vec![
                "param_0".to_string(),
                "param_1".to_string(),
                "param_2".to_string()
            ]
        );
        assert_eq!(
            emitted.params.get("param_2"),
            Some(&serde_json::json!("fuzzy"))
        );

        let validated = validate_intent(&part_usage_ontology(), intent).unwrap();
        assert_eq!(
            validated.params.keys().cloned().collect::<Vec<_>>(),
            vec![
                "param_0".to_string(),
                "param_1".to_string(),
                "param_2".to_string()
            ]
        );
    }

    #[test]
    fn not_exists_correlated_alias_at_sub_pattern_start() {
        let mut intent = not_exists_intent();
        intent.not_exists[0] = SubPattern {
            start: node("Part", "part"),
            traverse: vec![step("HAS_USAGE", Direction::Out, node("Usage", "u"))],
            filter: vec![filter("u", "match_method", serde_json::json!("exact"))],
        };
        let validated = validate_intent(&part_usage_ontology(), intent).unwrap();
        let ast = build_ast(&part_usage_ontology(), &validated).unwrap();
        // Correlated node is emitted bare, new node keeps its label.
        assert_eq!(
            ast.not_exists[0].pattern.nodes[0].labels,
            Vec::<String>::new()
        );
        assert_eq!(ast.not_exists[0].pattern.nodes[1].labels, vec!["Usage"]);
        let emitted =
            crate::emit::emit_query(crate::emit::Dialect::Cypher25, &ast, &validated.params)
                .unwrap();
        assert!(
            emitted
                .query
                .contains("NOT EXISTS { MATCH (part)-[:HAS_USAGE]->(u:Usage)"),
            "{}",
            emitted.query
        );
    }

    #[test]
    fn not_exists_requires_a_correlated_alias() {
        let mut intent = not_exists_intent();
        intent.not_exists[0] = usage_not_exists(node("Usage", "u"), node("Part", "p2"));
        let err = validate_intent(&part_usage_ontology(), intent).unwrap_err();
        assert!(
            err.to_string()
                .contains("not_exists[0]: no correlated alias"),
            "{err}"
        );
    }

    #[test]
    fn not_exists_correlated_alias_must_match_main_class() {
        let mut intent = not_exists_intent();
        intent.not_exists[0].traverse[0].to = node("Usage", "part");
        let err = validate_intent(&part_usage_ontology(), intent).unwrap_err();
        let msg = err.to_string();
        assert!(
            msg.contains("correlated alias 'part'")
                && msg.contains("class 'Part'")
                && msg.contains("'Usage'"),
            "{msg}"
        );
    }

    #[test]
    fn not_exists_rejects_duplicate_alias_inside_one_entry() {
        let mut intent = not_exists_intent();
        intent.not_exists[0] = usage_not_exists(node("Usage", "u"), node("Part", "u"));
        let err = validate_intent(&part_usage_ontology(), intent).unwrap_err();
        assert!(
            err.to_string()
                .contains("not_exists[0]: duplicate alias: u"),
            "{err}"
        );
    }

    #[test]
    fn not_exists_rejects_duplicate_alias_across_entries() {
        let mut intent = not_exists_intent();
        intent
            .not_exists
            .push(usage_not_exists(node("Usage", "u"), node("Part", "part")));
        let err = validate_intent(&part_usage_ontology(), intent).unwrap_err();
        assert!(
            err.to_string()
                .contains("not_exists[1]: duplicate alias: u"),
            "{err}"
        );
    }

    #[test]
    fn not_exists_alias_is_rejected_in_return() {
        let mut intent = not_exists_intent();
        intent.r#return = vec![ReturnItem {
            alias: "u".into(),
            property: Some("match_method".into()),
            aggregate: None,
            as_name: None,
        }];
        let err = validate_intent(&part_usage_ontology(), intent).unwrap_err();
        assert!(
            err.to_string()
                .contains("return alias 'u' is only bound inside not_exists"),
            "{err}"
        );
    }

    #[test]
    fn not_exists_alias_is_rejected_in_order_by() {
        let mut intent = not_exists_intent();
        intent.order_by = Some(OrderBy {
            alias: "u".into(),
            property: Some("match_method".into()),
            descending: false,
        });
        let err = validate_intent(&part_usage_ontology(), intent).unwrap_err();
        assert!(
            err.to_string()
                .contains("order_by alias 'u' is only bound inside not_exists"),
            "{err}"
        );
    }

    #[test]
    fn not_exists_alias_is_rejected_in_main_filter() {
        let mut intent = not_exists_intent();
        intent
            .filter
            .push(filter("u", "match_method", serde_json::json!("exact")));
        let err = validate_intent(&part_usage_ontology(), intent).unwrap_err();
        assert!(
            err.to_string()
                .contains("filter alias 'u' is only bound inside not_exists"),
            "{err}"
        );
    }

    #[test]
    fn not_exists_filter_cannot_use_another_entry_alias() {
        let mut intent = not_exists_intent();
        intent.not_exists.push(SubPattern {
            start: node("Usage", "u2"),
            traverse: vec![step("USES_ITEM", Direction::Out, node("Part", "part"))],
            filter: vec![filter("u", "match_method", serde_json::json!("x"))],
        });
        let err = validate_intent(&part_usage_ontology(), intent).unwrap_err();
        assert!(
            err.to_string()
                .contains("not_exists[1]: filter alias not in sub-pattern: u"),
            "{err}"
        );
    }

    #[test]
    fn not_exists_rejects_relationship_origin_mismatch() {
        let mut intent = not_exists_intent();
        intent.not_exists[0] = SubPattern {
            start: node("Part", "part"),
            traverse: vec![step("USES_ITEM", Direction::Out, node("Usage", "u"))],
            filter: vec![],
        };
        let err = validate_intent(&part_usage_ontology(), intent).unwrap_err();
        assert!(
            err.to_string().contains(
                "relationship 'USES_ITEM' cannot start from class 'Part' with direction 'out'"
            ),
            "{err}"
        );
    }

    fn model_lineage_ontology() -> CanonicalOntology {
        CanonicalOntology {
            classes: vec![
                ClassDef {
                    name: "Model".into(),
                    iri: None,
                    super_classes: vec![],
                    description: None,
                },
                ClassDef {
                    name: "Dataset".into(),
                    iri: None,
                    super_classes: vec![],
                    description: None,
                },
            ],
            relationships: vec![RelDef {
                name: "derived_from".into(),
                iri: None,
                from_class: Some("Model".into()),
                to_class: Some("Dataset".into()),
                direction: crate::com::RelDirection::Out,
                properties: vec![],
            }],
            properties: vec![],
            constraints: vec![],
            namespaces: indexmap::IndexMap::new(),
            source: Default::default(),
        }
    }

    #[test]
    fn inbound_traverse_at_range_validates_and_emits_cypher() {
        let ont = model_lineage_ontology();
        let intent = Intent {
            start: node("Dataset", "ds"),
            traverse: vec![step("derived_from", Direction::In, node("Model", "m"))],
            filter: vec![],
            not_exists: vec![],
            r#return: vec![ReturnItem {
                alias: "m".into(),
                property: None,
                aggregate: Some(crate::intent::AggregateFn::Count),
                as_name: None,
            }],
            order_by: None,
            limit: None,
            skip: None,
            optional: false,
            distinct: false,
        };
        let validated = validate_intent(&ont, intent).expect("inbound at to_class");
        let ast = build_ast(&ont, &validated).unwrap();
        let emitted = Cypher25Emitter.emit(&ast, &validated.params).unwrap();
        assert_eq!(
            emitted.query,
            "CYPHER 25\nMATCH (ds:Dataset)<-[:derived_from]-(m:Model)\nRETURN count(m)"
        );
    }

    #[test]
    fn both_traverse_allows_either_end() {
        let ont = model_lineage_ontology();
        let from_dataset = Intent {
            start: node("Dataset", "ds"),
            traverse: vec![step("derived_from", Direction::Both, node("Model", "m"))],
            filter: vec![],
            not_exists: vec![],
            r#return: vec![ReturnItem {
                alias: "m".into(),
                property: None,
                aggregate: Some(crate::intent::AggregateFn::Count),
                as_name: None,
            }],
            order_by: None,
            limit: None,
            skip: None,
            optional: false,
            distinct: false,
        };
        validate_intent(&ont, from_dataset).expect("both from to_class end");

        let from_model = Intent {
            start: node("Model", "m"),
            traverse: vec![step("derived_from", Direction::Both, node("Dataset", "ds"))],
            filter: vec![],
            not_exists: vec![],
            r#return: vec![ReturnItem {
                alias: "ds".into(),
                property: None,
                aggregate: Some(crate::intent::AggregateFn::Count),
                as_name: None,
            }],
            order_by: None,
            limit: None,
            skip: None,
            optional: false,
            distinct: false,
        };
        validate_intent(&ont, from_model).expect("both from from_class end");
    }

    #[test]
    fn wrong_end_outbound_from_range_is_rejected() {
        let ont = model_lineage_ontology();
        let intent = Intent {
            start: node("Dataset", "ds"),
            traverse: vec![step("derived_from", Direction::Out, node("Model", "m"))],
            filter: vec![],
            not_exists: vec![],
            r#return: vec![],
            order_by: None,
            limit: None,
            skip: None,
            optional: false,
            distinct: false,
        };
        let err = validate_intent(&ont, intent).unwrap_err();
        assert!(
            err.to_string().contains("direction 'out'")
                && err.to_string().contains("from_class 'Model'")
                && err.to_string().contains("to_class 'Dataset'"),
            "{err}"
        );
    }

    #[test]
    fn multi_hop_mixing_inbound_and_outbound() {
        let ont = part_usage_ontology();
        let intent = Intent {
            start: node("Usage", "u"),
            traverse: vec![
                step("USES_ITEM", Direction::Out, node("Part", "part")),
                step("USES_ITEM", Direction::In, node("Usage", "u2")),
            ],
            filter: vec![],
            not_exists: vec![],
            r#return: vec![ReturnItem {
                alias: "u2".into(),
                property: Some("match_method".into()),
                aggregate: None,
                as_name: None,
            }],
            order_by: None,
            limit: None,
            skip: None,
            optional: false,
            distinct: false,
        };
        let validated = validate_intent(&ont, intent).expect("in then out");
        let ast = build_ast(&ont, &validated).unwrap();
        let emitted = Cypher25Emitter.emit(&ast, &validated.params).unwrap();
        assert_eq!(
            emitted.query,
            "CYPHER 25\n\
             MATCH (u:Usage)-[:USES_ITEM]->(part:Part)<-[:USES_ITEM]-(u2:Usage)\n\
             RETURN u2.match_method"
        );
    }

    #[test]
    fn not_exists_rejects_relationship_target_mismatch() {
        let mut intent = not_exists_intent();
        intent.not_exists[0] = usage_not_exists(node("Usage", "u"), node("Usage", "u2"));
        let err = validate_intent(&part_usage_ontology(), intent).unwrap_err();
        assert!(
            err.to_string().contains("cannot start from class 'Usage'")
                && err.to_string().contains("to_class 'Part'"),
            "{err}"
        );
    }

    #[test]
    fn not_exists_rejects_unknown_property_in_sub_filter() {
        let mut intent = not_exists_intent();
        intent.not_exists[0].filter[0].property = "nope".into();
        let err = validate_intent(&part_usage_ontology(), intent).unwrap_err();
        assert!(
            err.to_string()
                .contains("unknown property 'nope' on class 'Usage'"),
            "{err}"
        );
    }

    #[test]
    fn not_exists_is_rejected_with_optional() {
        let mut intent = not_exists_intent();
        intent.optional = true;
        let err = validate_intent(&part_usage_ontology(), intent).unwrap_err();
        assert!(
            err.to_string()
                .contains("optional: true cannot be combined with not_exists"),
            "{err}"
        );
    }

    #[test]
    fn not_exists_requires_at_least_one_traverse_step() {
        let mut intent = not_exists_intent();
        intent.not_exists[0].traverse.clear();
        let err = validate_intent(&part_usage_ontology(), intent).unwrap_err();
        assert!(
            err.to_string()
                .contains("not_exists[0]: sub-pattern must have at least one traverse step"),
            "{err}"
        );
    }

    #[test]
    fn ast_without_not_exists_serializes_without_the_field() {
        let ontology = sample_ontology();
        let validated = validate_intent(&ontology, sample_intent()).unwrap();
        let ast = build_ast(&ontology, &validated).unwrap();
        let value = serde_json::to_value(&ast).unwrap();
        assert!(value.get("not_exists").is_none(), "{value}");
    }

    #[test]
    fn validates_and_builds_ast() {
        let ont = sample_ontology();
        let validated = validate_intent(&ont, sample_intent()).unwrap();
        let ast = build_ast(&ont, &validated).unwrap();
        assert_eq!(ast.filters.len(), 1);
        assert_eq!(ast.limit, Some(10));
    }

    #[test]
    fn rejects_unknown_class() {
        let ont = sample_ontology();
        let mut intent = sample_intent();
        intent.start.class = "Robot".into();
        assert!(validate_intent(&ont, intent).is_err());
    }

    /// Before identifier validation, hostile `as_name` values were interpolated
    /// into Cypher and could break out of the AS clause (backticks, comments,
    /// extra RETURN fragments). This test locks the rejection.
    #[test]
    fn rejects_hostile_as_name_breakout() {
        let ont = sample_ontology();
        let hostile = [
            "name` RETURN 1 //",
            "name} RETURN 1 //",
            "name RETURN 1",
            "x AS y",
            "n; MATCH (x)",
        ];
        for as_name in hostile {
            let mut intent = sample_intent();
            intent.r#return[0].as_name = Some(as_name.into());
            let err = validate_intent(&ont, intent).expect_err(as_name);
            let msg = err.to_string();
            assert!(
                msg.contains("invalid Cypher identifier") && msg.contains("as_name"),
                "as_name={as_name:?}: {msg}"
            );
        }
    }

    #[test]
    fn rejects_hostile_alias_breakout() {
        let ont = sample_ontology();
        let mut intent = sample_intent();
        // Keep filter/return aliases consistent so only start.alias triggers.
        intent.start.alias = "p} //".into();
        intent.filter[0].alias = "p} //".into();
        let err = validate_intent(&ont, intent).expect_err("hostile start.alias");
        assert!(
            err.to_string().contains("invalid Cypher identifier"),
            "{err}"
        );
    }

    #[test]
    fn rejects_order_by_unknown_alias() {
        let ont = sample_ontology();
        let mut intent = sample_intent();
        intent.order_by = Some(OrderBy {
            alias: "missing".into(),
            property: Some("name".into()),
            descending: false,
        });
        let err = validate_intent(&ont, intent).expect_err("unknown order_by");
        assert!(err.to_string().contains("order_by alias"), "{err}");
    }

    #[test]
    fn rejects_order_by_alias_not_in_return() {
        let ont = sample_ontology();
        let mut intent = sample_intent();
        // `p` is in the pattern and used by filter, but not projected in return.
        intent.order_by = Some(OrderBy {
            alias: "p".into(),
            property: Some("age".into()),
            descending: true,
        });
        let err = validate_intent(&ont, intent).expect_err("unprojected order_by");
        assert!(err.to_string().contains("not projected in return"), "{err}");
    }

    #[test]
    fn accepts_order_by_projected_property_and_as_name() {
        let ont = sample_ontology();
        let mut intent = sample_intent();
        intent.order_by = Some(OrderBy {
            alias: "friend".into(),
            property: Some("name".into()),
            descending: true,
        });
        validate_intent(&ont, intent.clone()).expect("pattern+property order_by");

        intent.order_by = Some(OrderBy {
            alias: "name".into(),
            property: None,
            descending: false,
        });
        let validated = validate_intent(&ont, intent).expect("as_name order_by");
        let ast = build_ast(&ont, &validated).unwrap();
        let emitted = Cypher25Emitter.emit(&ast, &validated.params).unwrap();
        assert!(emitted.query.contains("ORDER BY name ASC"));
    }

    #[test]
    fn accepts_safe_identifiers() {
        assert!(is_safe_cypher_ident("p"));
        assert!(is_safe_cypher_ident("_x"));
        assert!(is_safe_cypher_ident("supplier_name"));
        assert!(!is_safe_cypher_ident(""));
        assert!(!is_safe_cypher_ident("1a"));
        assert!(!is_safe_cypher_ident("a-b"));
        assert!(!is_safe_cypher_ident("a b"));
        assert!(!is_safe_cypher_ident("a`b"));
    }

    // --- Issue #190: relationship properties on a traversed relationship.

    #[test]
    fn link_evidence_intent_emits_exact_cypher25() {
        let ont = link_evidence_ontology();
        let validated = validate_intent(&ont, link_evidence_intent()).expect("validate");
        let ast = build_ast(&ont, &validated).unwrap();
        let emitted = Cypher25Emitter.emit(&ast, &validated.params).unwrap();
        assert_eq!(
            emitted.query,
            "CYPHER 25\n\
             MATCH (d:Dataset)-[link:uses]->(robot:Robot)\n\
             FILTER robot.id = $param_0\n\
             RETURN d.id AS dataset, link.asserting_source AS source\n\
             ORDER BY link.asserting_source ASC"
        );
        assert_eq!(
            emitted.params.get("param_0"),
            Some(&serde_json::json!("so101"))
        );
    }

    #[test]
    fn rejects_unknown_relationship_property_in_filter() {
        let ont = link_evidence_ontology();
        let mut intent = link_evidence_intent();
        intent.filter[0] = filter("link", "asserting_sourcee", serde_json::json!("x"));
        let err = validate_intent(&ont, intent).expect_err("unknown rel property");
        assert_eq!(
            err.to_string(),
            "validation error: unknown property 'asserting_sourcee' on relationship 'uses'"
        );
    }

    #[test]
    fn rejects_unknown_relationship_property_in_return() {
        let ont = link_evidence_ontology();
        let mut intent = link_evidence_intent();
        intent.r#return[1].property = Some("nope".into());
        let err = validate_intent(&ont, intent).expect_err("unknown rel property");
        assert_eq!(
            err.to_string(),
            "validation error: unknown property 'nope' on relationship 'uses'"
        );
    }

    #[test]
    fn rejects_unknown_relationship_property_in_order_by() {
        let ont = link_evidence_ontology();
        let mut intent = link_evidence_intent();
        intent.order_by = Some(OrderBy {
            alias: "link".into(),
            property: Some("nope".into()),
            descending: false,
        });
        let err = validate_intent(&ont, intent).expect_err("unknown rel property");
        assert_eq!(
            err.to_string(),
            "validation error: unknown property 'nope' on relationship 'uses' in order_by"
        );
    }

    #[test]
    fn rejects_relationship_alias_colliding_with_node_alias() {
        let ont = link_evidence_ontology();
        // Collides with the start alias.
        let mut intent = link_evidence_intent();
        intent.traverse[0].alias = Some("d".into());
        let err = validate_intent(&ont, intent).expect_err("collision with start alias");
        assert_eq!(err.to_string(), "validation error: duplicate alias: d");

        // Collides with a later node alias of the main pattern.
        let mut intent = link_evidence_intent();
        intent.traverse[0].alias = Some("robot".into());
        let err = validate_intent(&ont, intent).expect_err("collision with to alias");
        assert_eq!(err.to_string(), "validation error: duplicate alias: robot");

        // Collides with a node alias bound inside not_exists.
        let mut intent = link_evidence_intent();
        intent.traverse[0].alias = Some("u".into());
        intent.not_exists = vec![SubPattern {
            start: node("Robot", "robot2"),
            traverse: vec![step("uses", Direction::In, node("Dataset", "u"))],
            filter: vec![],
        }];
        let err = validate_intent(&ont, intent).expect_err("collision with not_exists alias");
        assert_eq!(err.to_string(), "validation error: duplicate alias: u");
    }

    #[test]
    fn rejects_relationship_alias_on_variable_length_step() {
        let ont = link_evidence_ontology();
        for (min_hops, max_hops) in [(Some(1), None), (None, Some(3)), (Some(1), Some(3))] {
            let mut intent = link_evidence_intent();
            intent.traverse[0].min_hops = min_hops;
            intent.traverse[0].max_hops = max_hops;
            let err = validate_intent(&ont, intent).expect_err("variable-length step with alias");
            let msg = err.to_string();
            assert!(
                msg.contains("relationship alias 'link'") && msg.contains("single-hop step"),
                "hops=({min_hops:?}, {max_hops:?}): {msg}"
            );
        }
        // Both bounds exactly 1 stays a single hop and is allowed.
        let mut intent = link_evidence_intent();
        intent.traverse[0].min_hops = Some(1);
        intent.traverse[0].max_hops = Some(1);
        validate_intent(&ont, intent).expect("explicit single hop");
    }

    #[test]
    fn rejects_relationship_alias_inside_not_exists() {
        let ont = link_evidence_ontology();
        let mut intent = link_evidence_intent();
        intent.not_exists = vec![SubPattern {
            start: node("Dataset", "other"),
            traverse: vec![step_with_alias(
                "uses",
                Direction::Out,
                node("Robot", "other_robot"),
                "other_link",
            )],
            filter: vec![],
        }];
        let err = validate_intent(&ont, intent).expect_err("alias inside not_exists");
        assert_eq!(
            err.to_string(),
            "validation error: not_exists[0]: relationship alias is not supported in a sub-pattern"
        );
    }

    #[test]
    fn rejects_whole_relationship_return() {
        let ont = link_evidence_ontology();
        let mut intent = link_evidence_intent();
        intent.r#return[1] = ReturnItem {
            alias: "link".into(),
            property: None,
            aggregate: None,
            as_name: Some("the_link".into()),
        };
        let err = validate_intent(&ont, intent).expect_err("whole-relationship return");
        assert_eq!(
            err.to_string(),
            "validation error: return alias 'link' is a relationship alias and needs a property"
        );
    }

    #[test]
    fn rejects_whole_node_return() {
        let ont = link_evidence_ontology();
        let mut intent = link_evidence_intent();
        const EXPECTED_ALIAS: &str = "d";
        intent.r#return[0] = ReturnItem {
            alias: EXPECTED_ALIAS.into(),
            property: None,
            aggregate: None,
            as_name: Some("the_dataset".into()),
        };
        let err = validate_intent(&ont, intent).expect_err("whole-node return must be rejected");
        let msg = err.to_string();
        assert_eq!(
            msg,
            format!(
                "validation error: {ERR_WHOLE_NODE_RETURN}: return alias '{EXPECTED_ALIAS}' is a node alias and needs a property"
            )
        );
    }

    #[test]
    fn rejects_collect_whole_node_return() {
        let ont = link_evidence_ontology();
        let mut intent = link_evidence_intent();
        const EXPECTED_ALIAS: &str = "d";
        intent.r#return[0] = ReturnItem {
            alias: EXPECTED_ALIAS.into(),
            property: None,
            aggregate: Some(crate::intent::AggregateFn::Collect),
            as_name: Some("datasets".into()),
        };
        let err =
            validate_intent(&ont, intent).expect_err("collect on whole node must be rejected");
        let msg = err.to_string();
        assert!(msg.contains(ERR_WHOLE_NODE_RETURN), "{msg}");
        assert!(msg.contains(&format!("'{EXPECTED_ALIAS}'")), "{msg}");
    }

    #[test]
    fn accepts_count_on_node_alias_without_property() {
        let ont = link_evidence_ontology();
        let mut intent = link_evidence_intent();
        intent.r#return = vec![ReturnItem {
            alias: "d".into(),
            property: None,
            aggregate: Some(crate::intent::AggregateFn::Count),
            as_name: Some("dataset_count".into()),
        }];
        intent.order_by = None;
        validate_intent(&ont, intent).expect("count(node) without property must remain valid");
    }

    #[test]
    fn rejects_whole_relationship_order_by() {
        let ont = link_evidence_ontology();
        let mut intent = link_evidence_intent();
        intent.order_by = Some(OrderBy {
            alias: "link".into(),
            property: None,
            descending: false,
        });
        let err = validate_intent(&ont, intent).expect_err("whole-relationship order_by");
        assert_eq!(
            err.to_string(),
            "validation error: order_by alias 'link' is a relationship alias and needs a property"
        );
    }

    #[test]
    fn rejects_order_by_on_unprojected_relationship_alias() {
        let ont = link_evidence_ontology();
        let mut intent = link_evidence_intent();
        intent.r#return.truncate(1);
        let err = validate_intent(&ont, intent).expect_err("unprojected rel order_by");
        assert_eq!(
            err.to_string(),
            "validation error: order_by alias 'link' is not projected in return"
        );
    }

    #[test]
    fn filter_on_relationship_property_is_parameter_bound() {
        let ont = link_evidence_ontology();
        let mut intent = link_evidence_intent();
        intent.filter = vec![
            filter(
                "link",
                "asserting_source",
                serde_json::json!("https://example.org/datasets/a"),
            ),
            filter("robot", "id", serde_json::json!("so101")),
        ];
        let validated = validate_intent(&ont, intent).expect("validate");
        // Main filters keep their Intent-order numbering: the relationship
        // filter is just another filter.
        assert_eq!(
            validated.params.get("param_0"),
            Some(&serde_json::json!("https://example.org/datasets/a"))
        );
        assert_eq!(
            validated.params.get("param_1"),
            Some(&serde_json::json!("so101"))
        );
        let ast = build_ast(&ont, &validated).unwrap();
        let emitted = Cypher25Emitter.emit(&ast, &validated.params).unwrap();
        assert_eq!(
            emitted.query,
            "CYPHER 25\n\
             MATCH (d:Dataset)-[link:uses]->(robot:Robot)\n\
             FILTER link.asserting_source = $param_0 AND robot.id = $param_1\n\
             RETURN d.id AS dataset, link.asserting_source AS source\n\
             ORDER BY link.asserting_source ASC"
        );
    }

    #[test]
    fn accepts_aggregates_over_relationship_properties() {
        let ont = link_evidence_ontology();
        let mut intent = link_evidence_intent();
        intent.r#return = vec![
            ReturnItem {
                alias: "d".into(),
                property: Some("id".into()),
                aggregate: None,
                as_name: Some("dataset".into()),
            },
            ReturnItem {
                alias: "link".into(),
                property: Some("asserting_source".into()),
                aggregate: Some(crate::intent::AggregateFn::Collect),
                as_name: Some("sources".into()),
            },
        ];
        intent.order_by = None;
        let validated = validate_intent(&ont, intent).expect("validate");
        let ast = build_ast(&ont, &validated).unwrap();
        let emitted = Cypher25Emitter.emit(&ast, &validated.params).unwrap();
        assert!(
            emitted
                .query
                .contains("collect(link.asserting_source) AS sources"),
            "{}",
            emitted.query
        );
    }

    #[test]
    fn rejects_hostile_relationship_alias() {
        let ont = link_evidence_ontology();
        let mut intent = link_evidence_intent();
        intent.traverse[0].alias = Some("link} //".into());
        let err = validate_intent(&ont, intent).expect_err("hostile traverse.alias");
        let msg = err.to_string();
        assert!(
            msg.contains("invalid Cypher identifier") && msg.contains("traverse.alias"),
            "{msg}"
        );
    }

    #[test]
    fn rejects_filter_on_unknown_relationship_alias() {
        let ont = link_evidence_ontology();
        let mut intent = link_evidence_intent();
        intent.filter[0].alias = "ghost_link".into();
        let err = validate_intent(&ont, intent).expect_err("unknown rel alias");
        assert_eq!(
            err.to_string(),
            "validation error: filter alias not in pattern: ghost_link"
        );
    }

    #[test]
    fn param_name_matches_format_expression() {
        for i in [0usize, 9, 10, 99, 100, 12345, usize::MAX] {
            assert_eq!(param_name(i), format!("param_{i}"));
        }
    }

    #[test]
    fn build_ast_and_validate_intent_bind_eleven_plus_filters_across_main_and_not_exists() {
        let ont = sample_ontology();
        let mut intent = sample_intent();
        intent.filter = (0..7)
            .map(|i| FilterExpr {
                alias: "p".into(),
                property: "age".into(),
                op: FilterOp::Gte,
                value: serde_json::json!(i),
            })
            .collect();
        intent.not_exists = vec![SubPattern {
            start: NodeRef {
                class: "Person".into(),
                alias: "p".into(),
            },
            traverse: vec![TraverseStep {
                relationship: "knows".into(),
                direction: Direction::Out,
                from: None,
                to: NodeRef {
                    class: "Person".into(),
                    alias: "blocked".into(),
                },
                alias: None,
                min_hops: None,
                max_hops: None,
            }],
            filter: (7..12)
                .map(|i| FilterExpr {
                    alias: "blocked".into(),
                    property: "age".into(),
                    op: FilterOp::Eq,
                    value: serde_json::json!(i),
                })
                .collect(),
        }];

        let validated = validate_intent(&ont, intent).expect("12-filter intent should validate");
        let ast = build_ast(&ont, &validated).expect("build_ast should succeed");

        assert_eq!(validated.params().len(), 12);
        assert_eq!(ast.filters.len(), 7);
        assert_eq!(ast.not_exists.len(), 1);
        assert_eq!(ast.not_exists[0].filters.len(), 5);

        let expected_keys: Vec<String> = (0..12).map(|i| format!("param_{i}")).collect();
        let actual_keys: Vec<String> = validated.params().keys().cloned().collect();
        assert_eq!(actual_keys, expected_keys);

        for (i, filter) in ast.filters.iter().enumerate() {
            let key = format!("param_{i}");
            assert_eq!(filter.param_name, key);
            assert_eq!(validated.params().get(&key), Some(&serde_json::json!(i)));
        }
        for (offset, filter) in ast.not_exists[0].filters.iter().enumerate() {
            let i = 7 + offset;
            let key = format!("param_{i}");
            assert_eq!(filter.param_name, key);
            assert_eq!(validated.params().get(&key), Some(&serde_json::json!(i)));
        }

        // Explicitly confirm multi-digit parameter names (`param_10` and above).
        assert_eq!(ast.not_exists[0].filters[3].param_name, "param_10");
        assert_eq!(
            validated.params().get("param_10"),
            Some(&serde_json::json!(10))
        );
        assert_eq!(ast.not_exists[0].filters[4].param_name, "param_11");
        assert_eq!(
            validated.params().get("param_11"),
            Some(&serde_json::json!(11))
        );
    }
}

#[cfg(kani)]
mod kani_proofs {
    use super::*;
    use crate::intent::{FilterExpr, FilterOp, NodeRef, ReturnItem, SubPattern};

    fn any_filter_op() -> FilterOp {
        match kani::any::<u8>() % 8 {
            0 => FilterOp::Eq,
            1 => FilterOp::Neq,
            2 => FilterOp::Lt,
            3 => FilterOp::Lte,
            4 => FilterOp::Gt,
            5 => FilterOp::Gte,
            6 => FilterOp::In,
            _ => FilterOp::Contains,
        }
    }

    /// Exhaustively verify `is_safe_cypher_ident` on all valid UTF-8 strings up
    /// to 4 bytes: no panic, and acceptance matches `^[A-Za-z_][A-Za-z0-9_]*$`.
    #[kani::proof]
    #[kani::unwind(6)]
    fn verify_is_safe_cypher_ident_grammar() {
        let buf: [u8; 4] = kani::any();
        let len: usize = kani::any();
        kani::assume(len <= buf.len());

        let Ok(s) = std::str::from_utf8(&buf[..len]) else {
            return;
        };

        let bytes = s.as_bytes();
        let expected = !bytes.is_empty()
            && (bytes[0].is_ascii_alphabetic() || bytes[0] == b'_')
            && bytes[1..]
                .iter()
                .all(|b| b.is_ascii_alphanumeric() || *b == b'_');

        assert!(is_safe_cypher_ident(s) == expected);
    }

    fn assert_bytes_eq(a: &[u8], b: &[u8]) {
        assert!(a.len() == b.len());
        if !a.is_empty() {
            let i: usize = kani::any();
            kani::assume(i < a.len());
            assert!(a[i] == b[i]);
        }
    }

    /// Exhaustively verify parameter-binding invariants across parameter
    /// collection (`bind_filter_params_entries`) and AST construction
    /// (`build_ast_for_intent`) for 2 filters across all `FilterOp` variants
    /// and arbitrary `i64` values:
    /// - no panic
    /// - every filter value is bound under sequential `param_i` keys in order
    /// - `QueryAst` references only `param_i` (never raw values)
    #[kani::proof]
    #[kani::unwind(4)]
    fn verify_param_binding_sequential_and_ast_isolated() {
        let op0 = any_filter_op();
        let op1 = any_filter_op();
        let raw0: i64 = kani::any();
        let raw1: i64 = kani::any();

        let intent = Intent {
            start: NodeRef {
                class: String::from("P"),
                alias: String::from("p"),
            },
            traverse: vec![],
            filter: vec![
                FilterExpr {
                    alias: String::from("p"),
                    property: String::from("k"),
                    op: op0,
                    value: serde_json::Value::from(raw0),
                },
                FilterExpr {
                    alias: String::from("p"),
                    property: String::from("k"),
                    op: op1,
                    value: serde_json::Value::from(raw1),
                },
            ],
            not_exists: vec![],
            r#return: vec![ReturnItem {
                alias: String::from("p"),
                property: None,
                aggregate: None,
                as_name: None,
            }],
            order_by: None,
            limit: None,
            skip: None,
            optional: false,
            distinct: false,
        };

        let bound = bind_filter_params_entries(&intent);
        let ast = build_ast_for_intent(&intent);

        assert!(bound.len() == 2);
        assert!(ast.filters.len() == 2);

        assert_bytes_eq(bound[0].0.as_bytes(), b"param_0");
        assert!(bound[0].1.as_i64() == Some(raw0));
        assert_bytes_eq(ast.filters[0].param_name.as_bytes(), b"param_0");

        assert_bytes_eq(bound[1].0.as_bytes(), b"param_1");
        assert!(bound[1].1.as_i64() == Some(raw1));
        assert_bytes_eq(ast.filters[1].param_name.as_bytes(), b"param_1");

        // Avoid unwinding serde_json::Value's recursive BTreeMap Drop impl.
        std::mem::forget(bound);
        std::mem::forget(intent);
    }

    /// Exhaustively verify parameter-binding continuation from main filters
    /// into `not_exists` sub-pattern filters across all `FilterOp` variants
    /// and arbitrary `i64` values:
    /// - no panic
    /// - counter continues (`param_0` then `param_1`) without resetting
    /// - values keep their Intent order and AST references only `param_i`
    #[kani::proof]
    #[kani::unwind(4)]
    fn verify_param_binding_continues_into_not_exists() {
        let op0 = any_filter_op();
        let op1 = any_filter_op();
        let raw0: i64 = kani::any();
        let raw1: i64 = kani::any();

        let intent = Intent {
            start: NodeRef {
                class: String::from("P"),
                alias: String::from("p"),
            },
            traverse: vec![],
            filter: vec![FilterExpr {
                alias: String::from("p"),
                property: String::from("k"),
                op: op0,
                value: serde_json::Value::from(raw0),
            }],
            not_exists: vec![SubPattern {
                start: NodeRef {
                    class: String::from("P"),
                    alias: String::from("p"),
                },
                traverse: vec![],
                filter: vec![FilterExpr {
                    alias: String::from("p"),
                    property: String::from("k"),
                    op: op1,
                    value: serde_json::Value::from(raw1),
                }],
            }],
            r#return: vec![ReturnItem {
                alias: String::from("p"),
                property: None,
                aggregate: None,
                as_name: None,
            }],
            order_by: None,
            limit: None,
            skip: None,
            optional: false,
            distinct: false,
        };

        let bound = bind_filter_params_entries(&intent);
        let ast = build_ast_for_intent(&intent);

        assert!(bound.len() == 2);
        assert!(ast.filters.len() == 1);
        assert!(ast.not_exists.len() == 1);
        assert!(ast.not_exists[0].filters.len() == 1);

        assert_bytes_eq(bound[0].0.as_bytes(), b"param_0");
        assert!(bound[0].1.as_i64() == Some(raw0));
        assert_bytes_eq(ast.filters[0].param_name.as_bytes(), b"param_0");

        assert_bytes_eq(bound[1].0.as_bytes(), b"param_1");
        assert!(bound[1].1.as_i64() == Some(raw1));
        assert_bytes_eq(
            ast.not_exists[0].filters[0].param_name.as_bytes(),
            b"param_1",
        );

        // Avoid unwinding serde_json::Value's recursive BTreeMap Drop impl.
        std::mem::forget(bound);
        std::mem::forget(intent);
    }
}
