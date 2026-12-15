use crate::intent::{Direction, OrderBy, ReturnItem, SubPattern};
use crate::validate::{build_ast, validate_intent};

use super::support::{
    emit, filter, node, not_exists_intent, part_usage_ontology, step, usage_not_exists,
};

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
