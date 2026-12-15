use crate::emit::{Cypher25Emitter, QueryEmitter};
use crate::intent::{Direction, FilterExpr, FilterOp, NodeRef, OrderBy, SubPattern, TraverseStep};
use crate::validate::{build_ast, is_safe_cypher_ident, validate_intent};

use super::super::params::param_name;
use super::support::{sample_intent, sample_ontology};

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
