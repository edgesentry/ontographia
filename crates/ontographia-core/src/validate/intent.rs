use crate::com::CanonicalOntology;
use crate::error::{OntographiaError, Result};
use crate::intent::Intent;
use indexmap::IndexMap;

use super::identifiers::{ERR_WHOLE_NODE_RETURN, require_safe_ident};
use super::params::bind_filter_params_entries;
use super::traverse::validate_traverse_step;
use super::validated::ValidatedIntent;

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
