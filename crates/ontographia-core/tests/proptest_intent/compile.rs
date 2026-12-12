// Properties: deterministic compilation and filter values as parameters.

use ontographia_core::emit::Dialect;
use ontographia_core::intent::Intent;
use ontographia_core::{Engine, OntographiaError};
use proptest::prelude::*;
use serde_json::Value;

use crate::model::{build_intent, filter_values, Model};
use crate::support::{arb_plan, config, Picker, Plan};
use crate::vocabulary::json;

pub const DIALECTS: [Dialect; 3] = [Dialect::Cypher25, Dialect::Cypher5, Dialect::Gql];

fn engine_and_intent(plan: &Plan) -> (Engine, Intent) {
    let mut p = Picker::new(&plan.picks);
    let model = Model::from_picker(&mut p);
    let intent = build_intent(&model, &mut p, &plan.values, false);
    (Engine::new(model.ontology()), intent)
}

fn build(
    engine: &Engine,
    intent: &Intent,
    dialect: Dialect,
) -> Result<(String, String), TestCaseError> {
    let emitted = engine
        .build(intent.clone(), dialect)
        .map_err(|e: OntographiaError| {
            TestCaseError::fail(format!(
                "valid Intent failed to compile: {e}: {}",
                json(intent)
            ))
        })?;
    // The params map is serialised so its key order is part of the comparison.
    let params = serde_json::to_string(&emitted.params).expect("params serialise");
    Ok((emitted.query, params))
}

fn prop_compilation_is_deterministic(plan: &Plan) -> Result<(), TestCaseError> {
    let (engine, intent) = engine_and_intent(plan);
    let text = json(&intent);
    let reparsed: Intent = serde_json::from_str(&text).expect("an Intent round-trips");
    prop_assert_eq!(&reparsed, &intent);
    let value: Value = serde_json::from_str(&text).expect("valid JSON");

    for dialect in DIALECTS {
        let first = build(&engine, &intent, dialect)?;
        let second = build(&engine, &intent, dialect)?;
        prop_assert_eq!(&first, &second);

        let from_json = engine
            .build_from_json(&value, dialect)
            .map_err(|e| TestCaseError::fail(format!("build_from_json failed: {e}: {text}")))?;
        let from_json = (
            from_json.query,
            serde_json::to_string(&from_json.params).expect("params serialise"),
        );
        prop_assert_eq!(&first, &from_json);

        let from_reparsed = build(&engine, &reparsed, dialect)?;
        prop_assert_eq!(&first, &from_reparsed);
    }
    Ok(())
}

/// Collect the `$name` tokens of a query, in order.
fn dollar_tokens(query: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut rest = query;
    while let Some(at) = rest.find('$') {
        let tail = &rest[at + 1..];
        let len = tail
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .unwrap_or(tail.len());
        tokens.push(tail[..len].to_string());
        rest = &tail[len..];
    }
    tokens
}

fn prop_filter_values_are_parameters(plan: &Plan) -> Result<(), TestCaseError> {
    let (engine, intent) = engine_and_intent(plan);
    let values = filter_values(&intent);
    let expected_keys: Vec<String> = (0..values.len()).map(|i| format!("param_{i}")).collect();

    for dialect in DIALECTS {
        let emitted = engine
            .build(intent.clone(), dialect)
            .map_err(|e| TestCaseError::fail(format!("{e}: {}", json(&intent))))?;
        let keys: Vec<String> = emitted.params.keys().cloned().collect();
        prop_assert_eq!(&keys, &expected_keys);
        for (key, value) in expected_keys.iter().zip(&values) {
            prop_assert_eq!(&emitted.params[key], *value);
        }

        // The query refers to every parameter exactly once, in order, and to
        // nothing else with a `$`.
        prop_assert_eq!(dollar_tokens(&emitted.query), expected_keys.clone());

        // No filter value leaks into the query text. String values carry a
        // `LIT<n>~` marker that the emitter never produces by itself.
        prop_assert!(!emitted.query.contains('~'), "{}", emitted.query);
        for value in &values {
            if let Value::String(s) = value {
                prop_assert!(!emitted.query.contains(s.as_str()), "{}", emitted.query);
            }
        }
    }
    Ok(())
}

proptest! {
    #![proptest_config(config())]

    #[test]
    fn compilation_is_deterministic(plan in arb_plan()) {
        prop_compilation_is_deterministic(&plan)?;
    }

    #[test]
    fn filter_values_are_parameters(plan in arb_plan()) {
        prop_filter_values_are_parameters(&plan)?;
    }
}
