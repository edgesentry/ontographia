use crate::intent::{FilterExpr, FilterOp, Intent, NodeRef, ReturnItem, SubPattern};

use super::ast::build_ast_for_intent;
use super::identifiers::is_safe_cypher_ident;
use super::params::bind_filter_params_entries;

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
