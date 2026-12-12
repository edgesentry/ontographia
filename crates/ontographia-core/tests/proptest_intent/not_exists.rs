// Property: `not_exists` correlation and isolation.
//
// A sub-pattern needs a traverse step and at least one main-pattern alias with
// the same class; its new aliases are unique across the Intent; the main
// filter, return and order_by cannot use an alias bound only inside it; and
// `optional: true` cannot be combined with it.

use ontographia_core::intent::{FilterExpr, FilterOp, Intent, OrderBy, ReturnItem};
use ontographia_core::validate::validate_intent;
use ontographia_core::{CanonicalOntology, Engine};
use proptest::prelude::*;
use serde_json::json;

use crate::compile::DIALECTS;
use crate::model::{build_intent, class_name, Model};
use crate::support::{arb_plan, config, Picker, Plan};
use crate::vocabulary::json;

struct Case {
    ontology: CanonicalOntology,
    intent: Intent,
    classes: usize,
}

fn case(plan: &Plan) -> Result<Case, TestCaseError> {
    let mut p = Picker::new(&plan.picks);
    let model = Model::from_picker(&mut p);
    let ontology = model.ontology();
    let intent = build_intent(&model, &mut p, &plan.values, true);
    prop_assert!(!intent.not_exists.is_empty());
    validate_intent(&ontology, intent.clone()).map_err(|e| {
        TestCaseError::fail(format!("valid Intent rejected: {e}: {}", json(&intent)))
    })?;
    Ok(Case {
        ontology,
        intent,
        classes: model.class_count(),
    })
}

fn rejected_with(case: &Case, intent: Intent, needle: &str) -> Result<(), TestCaseError> {
    match validate_intent(&case.ontology, intent.clone()) {
        Ok(_) => Err(TestCaseError::fail(format!("accepted: {}", json(&intent)))),
        Err(e) => {
            prop_assert!(e.to_string().contains(needle), "expected {needle:?} in {e}");
            Ok(())
        }
    }
}

fn prop_accepted_sub_patterns_compile(plan: &Plan) -> Result<(), TestCaseError> {
    let c = case(plan)?;
    let engine = Engine::new(c.ontology.clone());
    for dialect in DIALECTS {
        let emitted = engine
            .build(c.intent.clone(), dialect)
            .map_err(|e| TestCaseError::fail(format!("{e}: {}", json(&c.intent))))?;
        prop_assert_eq!(
            emitted.query.matches("NOT EXISTS {").count(),
            c.intent.not_exists.len()
        );
    }
    Ok(())
}

fn prop_sub_pattern_needs_a_step_and_a_correlated_alias(plan: &Plan) -> Result<(), TestCaseError> {
    let c = case(plan)?;
    let mut p = Picker::new(&plan.picks[plan.picks.len() / 2..]);
    let i = p.pick(c.intent.not_exists.len());

    // No traverse step.
    let mut no_step = c.intent.clone();
    no_step.not_exists[i].traverse.clear();
    rejected_with(&c, no_step, "at least one traverse step")?;

    // No main-pattern alias is reused: every alias of the sub-pattern is new.
    let main_aliases: Vec<String> = std::iter::once(c.intent.start.alias.clone())
        .chain(c.intent.traverse.iter().map(|s| s.to.alias.clone()))
        .collect();
    let mut uncorrelated = c.intent.clone();
    let sub = &mut uncorrelated.not_exists[i];
    for (k, node) in std::iter::once(&mut sub.start)
        .chain(sub.traverse.iter_mut().map(|s| &mut s.to))
        .enumerate()
    {
        if main_aliases.contains(&node.alias) {
            node.alias = format!("fresh{k}");
        }
    }
    rejected_with(&c, uncorrelated, "no correlated alias")?;

    // A correlated alias declared with another class than the main pattern gives it.
    let mut wrong_class = c.intent.clone();
    let start_class = &mut wrong_class.not_exists[i].start.class;
    let other = (0..c.classes)
        .map(class_name)
        .find(|name| *name != *start_class)
        .expect("an ontology has at least two classes");
    *start_class = other;
    rejected_with(&c, wrong_class, "correlated alias")
}

fn prop_new_sub_aliases_are_unique(plan: &Plan) -> Result<(), TestCaseError> {
    let c = case(plan)?;
    let mut p = Picker::new(&plan.picks[plan.picks.len() / 2..]);
    let i = p.pick(c.intent.not_exists.len());
    let mut duplicated = c.intent.clone();
    let again = duplicated.not_exists[i].clone();
    duplicated.not_exists.push(again);
    rejected_with(&c, duplicated, "duplicate alias")
}

fn prop_main_clauses_cannot_use_sub_only_aliases(plan: &Plan) -> Result<(), TestCaseError> {
    let c = case(plan)?;
    let sub_only = c.intent.not_exists[0].traverse[0].to.alias.clone();
    prop_assert!(sub_only.starts_with('s'));

    let mut filtered = c.intent.clone();
    filtered.filter.push(FilterExpr {
        alias: sub_only.clone(),
        property: "name0".into(),
        op: FilterOp::Eq,
        value: json!(1),
    });
    rejected_with(&c, filtered, "only bound inside not_exists")?;

    let mut returned = c.intent.clone();
    returned.r#return.push(ReturnItem {
        alias: sub_only.clone(),
        property: None,
        aggregate: None,
        as_name: None,
    });
    rejected_with(&c, returned, "only bound inside not_exists")?;

    let mut ordered = c.intent.clone();
    ordered.order_by = Some(OrderBy {
        alias: sub_only,
        property: None,
        descending: false,
    });
    rejected_with(&c, ordered, "only bound inside not_exists")
}

fn prop_optional_cannot_combine_with_not_exists(plan: &Plan) -> Result<(), TestCaseError> {
    let c = case(plan)?;
    let mut optional = c.intent.clone();
    optional.optional = true;
    rejected_with(
        &c,
        optional,
        "optional: true cannot be combined with not_exists",
    )
}

proptest! {
    #![proptest_config(config())]

    #[test]
    fn accepted_sub_patterns_compile_to_not_exists(plan in arb_plan()) {
        prop_accepted_sub_patterns_compile(&plan)?;
    }

    #[test]
    fn sub_pattern_needs_a_step_and_a_correlated_alias(plan in arb_plan()) {
        prop_sub_pattern_needs_a_step_and_a_correlated_alias(&plan)?;
    }

    #[test]
    fn new_sub_aliases_are_unique(plan in arb_plan()) {
        prop_new_sub_aliases_are_unique(&plan)?;
    }

    #[test]
    fn main_clauses_cannot_use_sub_only_aliases(plan in arb_plan()) {
        prop_main_clauses_cannot_use_sub_only_aliases(&plan)?;
    }

    #[test]
    fn optional_cannot_combine_with_not_exists(plan in arb_plan()) {
        prop_optional_cannot_combine_with_not_exists(&plan)?;
    }
}
