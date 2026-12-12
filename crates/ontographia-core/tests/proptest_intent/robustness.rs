// Property: rejection is an error, not a panic.
//
// `validate_intent` and `Engine::build` / `build_from_json` return a `Result`
// on arbitrary input. proptest reports a panic as a failure, so each property
// only has to call the entry points; when a result is `Ok`, it must also keep
// the guarantees of a validated Intent.

use ontographia_core::intent::Intent;
use ontographia_core::validate::{is_safe_cypher_ident, validate_intent};
use ontographia_core::Engine;
use proptest::prelude::*;
use serde_json::Value;

use crate::compile::DIALECTS;
use crate::identifiers::validated_identifiers;
use crate::model::{build_intent, Model};
use crate::support::{arb_json, arb_plan, config, Picker, Plan, HOSTILE_IDENTS};

fn collect_pointers(value: &Value, path: &mut String, out: &mut Vec<String>) {
    out.push(path.clone());
    let keep = path.len();
    match value {
        Value::Array(items) => {
            for (i, item) in items.iter().enumerate() {
                path.push_str(&format!("/{i}"));
                collect_pointers(item, path, out);
                path.truncate(keep);
            }
        }
        Value::Object(map) => {
            for (key, item) in map {
                path.push_str(&format!("/{key}"));
                collect_pointers(item, path, out);
                path.truncate(keep);
            }
        }
        _ => {}
    }
}

/// Apply one structural change at a random place in `doc`.
fn mutate(doc: &mut Value, p: &mut Picker, pool: &[Value]) {
    let mut pointers = Vec::new();
    collect_pointers(doc, &mut String::new(), &mut pointers);
    let target = pointers[p.pick(pointers.len())].clone();
    let replacement = match p.pick(3) {
        0 => pool[p.pick(pool.len())].clone(),
        1 => Value::String(HOSTILE_IDENTS[p.pick(HOSTILE_IDENTS.len())].to_string()),
        _ => Value::Null,
    };
    let remove = p.pick(4) == 0;
    if target.is_empty() {
        *doc = replacement;
        return;
    }
    let (parent, key) = target
        .rsplit_once('/')
        .expect("a non-root pointer has a parent");
    match doc.pointer_mut(parent) {
        Some(Value::Object(map)) if remove => {
            map.remove(key);
        }
        Some(Value::Array(items)) if remove => {
            items.remove(key.parse::<usize>().expect("an array index"));
        }
        _ => {
            if let Some(slot) = doc.pointer_mut(&target) {
                *slot = replacement;
            }
        }
    }
}

fn check_ok_keeps_guarantees(engine: &Engine, intent: Intent) -> Result<(), TestCaseError> {
    let Ok(validated) = validate_intent(engine.ontology(), intent.clone()) else {
        return Ok(());
    };
    prop_assert!(validated_identifiers(validated.intent())
        .iter()
        .all(|s| is_safe_cypher_ident(s)));
    for dialect in DIALECTS {
        if let Ok(emitted) = engine.build(intent.clone(), dialect) {
            prop_assert_eq!(emitted.query.matches('$').count(), emitted.params.len());
        }
    }
    Ok(())
}

fn prop_mutated_intent_never_panics(plan: &Plan, rounds: usize) -> Result<(), TestCaseError> {
    let mut p = Picker::new(&plan.picks);
    let model = Model::from_picker(&mut p);
    let engine = Engine::new(model.ontology());
    let with_sub = p.pick(2) == 0;
    let intent = build_intent(&model, &mut p, &plan.values, with_sub);
    let mut doc = serde_json::to_value(&intent).expect("an Intent serialises");
    for _ in 0..rounds {
        mutate(&mut doc, &mut p, &plan.values);
    }
    for dialect in DIALECTS {
        let _ = engine.build_from_json(&doc, dialect);
    }
    if let Ok(parsed) = serde_json::from_value::<Intent>(doc) {
        check_ok_keeps_guarantees(&engine, parsed)?;
    }
    Ok(())
}

fn prop_arbitrary_json_never_panics(plan: &Plan, doc: &Value) -> Result<(), TestCaseError> {
    let mut p = Picker::new(&plan.picks);
    let engine = Engine::new(Model::from_picker(&mut p).ontology());
    for dialect in DIALECTS {
        let _ = engine.build_from_json(doc, dialect);
    }
    if let Ok(parsed) = serde_json::from_value::<Intent>(doc.clone()) {
        check_ok_keeps_guarantees(&engine, parsed)?;
    }
    Ok(())
}

proptest! {
    #![proptest_config(config())]

    #[test]
    fn mutated_valid_intent_never_panics(plan in arb_plan(), rounds in 1usize..=3) {
        prop_mutated_intent_never_panics(&plan, rounds)?;
    }

    #[test]
    fn arbitrary_json_never_panics(plan in arb_plan(), doc in arb_json()) {
        prop_arbitrary_json_never_panics(&plan, &doc)?;
    }
}
