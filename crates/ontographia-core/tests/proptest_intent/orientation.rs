// Property: traversal orientation follows direction.
//
// For a declared relationship from class F to class T, `out` is valid from a
// class compatible with F to one compatible with T, `in` from T-compatible to
// F-compatible, and `both` accepts either; a mismatched orientation is
// rejected. The emitted arrow matches the direction. Checked in the main
// pattern and in a `not_exists` sub-pattern.

use ontographia_core::intent::{Direction, Intent, ReturnItem, SubPattern};
use ontographia_core::Engine;
use proptest::prelude::*;

use crate::compile::DIALECTS;
use crate::model::{node, rel_name, step, Model, DIRECTIONS};
use crate::support::{arb_plan, config, Picker, Plan};

const HOPS_PER_CASE: usize = 12;

fn arrow(rel: usize, dir: Direction) -> String {
    let r = rel_name(rel);
    match dir {
        Direction::Out => format!(")-[:{r}]->("),
        Direction::In => format!(")<-[:{r}]-("),
        Direction::Both => format!(")-[:{r}]-("),
    }
}

fn return_alias(alias: &str) -> Vec<ReturnItem> {
    vec![ReturnItem {
        alias: alias.into(),
        property: None,
        aggregate: None,
        as_name: None,
    }]
}

fn bare_intent(start: ontographia_core::intent::NodeRef) -> Intent {
    Intent {
        start,
        traverse: vec![],
        filter: vec![],
        not_exists: vec![],
        r#return: vec![],
        order_by: None,
        limit: None,
        skip: None,
        optional: false,
        distinct: false,
    }
}

fn prop_orientation_follows_direction(plan: &Plan) -> Result<(), TestCaseError> {
    let mut p = Picker::new(&plan.picks);
    let model = Model::from_picker(&mut p);
    let engine = Engine::new(model.ontology());

    for _ in 0..HOPS_PER_CASE {
        let rel = p.pick(model.rels.len());
        let dir = DIRECTIONS[p.pick(DIRECTIONS.len())];
        let cur = p.pick(model.class_count());
        let to = p.pick(model.class_count());
        let expected = model.hop_ok(rel, dir, cur, to);
        let context = format!(
            "rel {rel} {:?} {:?}: class {cur} -> class {to}",
            model.rels[rel], dir
        );

        let mut main = bare_intent(node(cur, "a0"));
        main.traverse = vec![step(rel, dir, node(to, "a1"))];
        main.r#return = return_alias("a1");

        let mut nested = bare_intent(node(cur, "a0"));
        nested.r#return = return_alias("a0");
        nested.not_exists = vec![SubPattern {
            start: node(cur, "a0"),
            traverse: vec![step(rel, dir, node(to, "s0"))],
            filter: vec![],
        }];

        for dialect in DIALECTS {
            for (where_, intent) in [("main", &main), ("not_exists", &nested)] {
                let result = engine.build(intent.clone(), dialect);
                prop_assert_eq!(
                    result.is_ok(),
                    expected,
                    "{} pattern, {}: {:?}",
                    where_,
                    context,
                    result
                );
                if let Ok(emitted) = result {
                    let want = arrow(rel, dir);
                    prop_assert!(
                        emitted.query.contains(&want),
                        "{} pattern, {}: missing {} in {}",
                        where_,
                        context,
                        want,
                        emitted.query
                    );
                }
            }
        }
    }
    Ok(())
}

/// Relationship 0 runs from class 0 to class 1, and class 0 is never a
/// subclass of class 1 (superclasses have a smaller index). Its own endpoints
/// are therefore legal in their declared orientation only: the reverse hops
/// are rejected for `out` and `in`, and `both` accepts either end.
fn prop_declared_endpoints_are_legal(plan: &Plan) -> Result<(), TestCaseError> {
    let mut p = Picker::new(&plan.picks);
    let model = Model::from_picker(&mut p);
    let engine = Engine::new(model.ontology());

    let hop = |dir, cur, to| {
        let mut intent = bare_intent(node(cur, "a0"));
        intent.traverse = vec![step(0, dir, node(to, "a1"))];
        intent.r#return = return_alias("a1");
        engine
            .build(intent, ontographia_core::Dialect::Cypher25)
            .is_ok()
    };
    prop_assert!(hop(Direction::Out, 0, 1));
    prop_assert!(hop(Direction::In, 1, 0));
    prop_assert!(!hop(Direction::Out, 1, 0));
    prop_assert!(!hop(Direction::In, 0, 1));
    prop_assert!(hop(Direction::Both, 0, 1));
    prop_assert!(hop(Direction::Both, 1, 0));
    Ok(())
}

proptest! {
    #![proptest_config(config())]

    #[test]
    fn traversal_orientation_follows_direction(plan in arb_plan()) {
        prop_orientation_follows_direction(&plan)?;
    }

    #[test]
    fn declared_endpoints_are_legal_in_their_orientation(plan in arb_plan()) {
        prop_declared_endpoints_are_legal(&plan)?;
    }
}
