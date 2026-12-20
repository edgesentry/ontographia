// Property: identifier safety.
//
// Every identifier taken from an Intent and interpolated into Cypher (aliases,
// `as_name`, property names) is a safe unquoted identifier, and an unsafe one
// is rejected with a validation error. Class and relationship names come from
// the ontology, not the Intent, and are backtick-quoted when they are not safe.

use ontographia_core::com::{CanonicalOntology, ClassDef, RelDef, RelDirection};
use ontographia_core::intent::{Intent, OrderBy, ReturnItem};
use ontographia_core::validate::{is_safe_cypher_ident, validate_intent};
use ontographia_core::Engine;
use proptest::prelude::*;
use proptest::sample::select;

use crate::compile::DIALECTS;
use crate::model::{build_intent, Model};
use crate::support::{arb_plan, check, Picker, Plan, HOSTILE_IDENTS};
use crate::vocabulary::json;

const FORBIDDEN: [char; 20] = [
    '-', ' ', '`', '.', ';', ')', '(', '$', '\'', '"', '\n', 'é', '日', '😀', '/', '{', '}', '\\',
    ':', '*',
];

fn safe_ident() -> impl Strategy<Value = String> {
    "[A-Za-z_][A-Za-z0-9_]{0,12}"
}

/// An identifier that is unsafe by construction.
fn unsafe_ident() -> impl Strategy<Value = String> {
    prop_oneof![
        2 => "[0-9][A-Za-z0-9_]{0,6}",
        3 => (safe_ident(), any::<prop::sample::Index>(), select(FORBIDDEN.to_vec())).prop_map(
            |(base, at, bad)| {
                let mut chars: Vec<char> = base.chars().collect();
                chars.insert(at.index(chars.len() + 1), bad);
                chars.into_iter().collect()
            }
        ),
        1 => select(HOSTILE_IDENTS.to_vec()).prop_map(String::from),
    ]
}

/// A place in an Intent where an identifier is interpolated into Cypher.
#[derive(Debug, Clone, Copy)]
enum Slot {
    StartAlias,
    ToAlias(usize),
    RelAlias(usize),
    FilterAlias(usize),
    FilterProperty(usize),
    ReturnAlias(usize),
    ReturnProperty(usize),
    ReturnAsName(usize),
    OrderAlias,
    SubStartAlias(usize),
    SubToAlias(usize, usize),
    SubFilterAlias(usize, usize),
    SubFilterProperty(usize, usize),
}

fn slots(intent: &Intent) -> Vec<Slot> {
    let mut out = vec![Slot::StartAlias, Slot::OrderAlias];
    for i in 0..intent.traverse.len() {
        out.push(Slot::ToAlias(i));
        out.push(Slot::RelAlias(i));
    }
    for i in 0..intent.filter.len() {
        out.push(Slot::FilterAlias(i));
        out.push(Slot::FilterProperty(i));
    }
    for (i, r) in intent.r#return.iter().enumerate() {
        out.push(Slot::ReturnAlias(i));
        out.push(Slot::ReturnAsName(i));
        if r.property.is_some() {
            out.push(Slot::ReturnProperty(i));
        }
    }
    for (i, sub) in intent.not_exists.iter().enumerate() {
        out.push(Slot::SubStartAlias(i));
        for j in 0..sub.traverse.len() {
            out.push(Slot::SubToAlias(i, j));
        }
        for j in 0..sub.filter.len() {
            out.push(Slot::SubFilterAlias(i, j));
            out.push(Slot::SubFilterProperty(i, j));
        }
    }
    out
}

fn set(intent: &mut Intent, slot: Slot, value: String) {
    match slot {
        Slot::StartAlias => intent.start.alias = value,
        Slot::ToAlias(i) => intent.traverse[i].to.alias = value,
        Slot::RelAlias(i) => intent.traverse[i].alias = Some(value),
        Slot::FilterAlias(i) => intent.filter[i].alias = value,
        Slot::FilterProperty(i) => intent.filter[i].property = value,
        Slot::ReturnAlias(i) => intent.r#return[i].alias = value,
        Slot::ReturnProperty(i) => intent.r#return[i].property = Some(value),
        Slot::ReturnAsName(i) => intent.r#return[i].as_name = Some(value),
        Slot::OrderAlias => {
            intent.order_by = Some(OrderBy {
                alias: value,
                property: None,
                descending: false,
            })
        }
        Slot::SubStartAlias(i) => intent.not_exists[i].start.alias = value,
        Slot::SubToAlias(i, j) => intent.not_exists[i].traverse[j].to.alias = value,
        Slot::SubFilterAlias(i, j) => intent.not_exists[i].filter[j].alias = value,
        Slot::SubFilterProperty(i, j) => intent.not_exists[i].filter[j].property = value,
    }
}

fn prop_unsafe_identifier_is_rejected(plan: &Plan, bad: &str) -> Result<(), TestCaseError> {
    let mut p = Picker::new(&plan.picks);
    let model = Model::from_picker(&mut p);
    let ontology = model.ontology();
    let intent = build_intent(&model, &mut p, &plan.values, false);
    prop_assert!(validate_intent(&ontology, intent.clone()).is_ok());

    let all = slots(&intent);
    let slot = all[p.pick(all.len())];
    let mut mutated = intent;
    set(&mut mutated, slot, bad.to_string());
    match validate_intent(&ontology, mutated.clone()) {
        Ok(_) => Err(TestCaseError::fail(format!(
            "accepted {bad:?} at {slot:?}: {}",
            json(&mutated)
        ))),
        Err(e) => {
            prop_assert!(e.to_string().contains("invalid Cypher identifier"), "{e}");
            Ok(())
        }
    }
}

/// Everything a validated Intent interpolates into Cypher is a safe identifier.
fn prop_validated_identifiers_are_safe(plan: &Plan) -> Result<(), TestCaseError> {
    let mut p = Picker::new(&plan.picks);
    let model = Model::from_picker(&mut p);
    let intent = build_intent(&model, &mut p, &plan.values, false);
    let validated = validate_intent(&model.ontology(), intent)
        .map_err(|e| TestCaseError::fail(e.to_string()))?;
    prop_assert!(validated_identifiers(validated.intent())
        .iter()
        .all(|s| is_safe_cypher_ident(s)));
    Ok(())
}

pub fn validated_identifiers(intent: &Intent) -> Vec<&str> {
    let mut out = vec![intent.start.alias.as_str()];
    let mut filters: Vec<_> = intent.filter.iter().collect();
    for step in &intent.traverse {
        out.push(&step.to.alias);
        out.extend(step.alias.as_deref());
    }
    for sub in &intent.not_exists {
        out.push(&sub.start.alias);
        out.extend(sub.traverse.iter().map(|s| s.to.alias.as_str()));
        filters.extend(sub.filter.iter());
    }
    for f in filters {
        out.push(&f.alias);
        out.push(&f.property);
    }
    for r in &intent.r#return {
        let ReturnItem {
            alias,
            property,
            as_name,
            ..
        } = r;
        out.push(alias);
        out.extend(property.as_deref());
        out.extend(as_name.as_deref());
    }
    if let Some(order) = &intent.order_by {
        out.push(&order.alias);
        out.extend(order.property.as_deref());
    }
    out
}

fn prop_unsafe_ontology_names_are_quoted(name_pick: usize) -> Result<(), TestCaseError> {
    let hostile = HOSTILE_IDENTS[name_pick % HOSTILE_IDENTS.len()];
    let class_name = format!("C{hostile}!");
    let rel_name = format!("R{hostile}!");
    let ontology = CanonicalOntology {
        classes: [class_name.as_str(), "Other"]
            .iter()
            .map(|name| ClassDef {
                name: name.to_string(),
                iri: None,
                super_classes: vec![],
                description: None,
                irdi: None,
                exact_mappings: vec![],
            })
            .collect(),
        relationships: vec![RelDef {
            name: rel_name.clone(),
            iri: None,
            from_class: Some(class_name.clone()),
            to_class: Some("Other".into()),
            direction: RelDirection::Out,
            properties: vec![],
        }],
        properties: vec![],
        constraints: vec![],
        namespaces: Default::default(),
        source: Default::default(),
    };
    let intent: Intent = serde_json::from_value(serde_json::json!({
        "start": {"class": class_name, "alias": "a0"},
        "traverse": [{"relationship": rel_name, "direction": "out",
                      "to": {"class": "Other", "alias": "a1"}}],
        "return": [{"alias": "a1", "aggregate": "count"}]
    }))
    .expect("a well-formed Intent");

    let quote = |name: &str| format!("`{}`", name.replace('`', "``"));
    let engine = Engine::new(ontology);
    for dialect in DIALECTS {
        let emitted = engine
            .build(intent.clone(), dialect)
            .map_err(|e| TestCaseError::fail(format!("{dialect:?}: {e}")))?;
        let node = format!("(a0:{})", quote(&class_name));
        let rel = format!("-[:{}]->", quote(&rel_name));
        prop_assert!(
            emitted.query.contains(&node),
            "{dialect:?}: {}",
            emitted.query
        );
        prop_assert!(
            emitted.query.contains(&rel),
            "{dialect:?}: {}",
            emitted.query
        );
    }
    Ok(())
}

#[test]
fn identifier_grammar_separates_safe_from_unsafe() {
    check((safe_ident(), unsafe_ident()), |(good, bad)| {
        prop_assert!(is_safe_cypher_ident(&good), "{good:?}");
        prop_assert!(!is_safe_cypher_ident(&bad), "{bad:?}");
        Ok(())
    });
}

#[test]
fn unsafe_identifier_in_any_slot_is_rejected() {
    check((arb_plan(), unsafe_ident()), |(plan, bad)| {
        prop_unsafe_identifier_is_rejected(&plan, &bad)
    });
}

#[test]
fn validated_intent_identifiers_are_safe() {
    check(arb_plan(), |plan| {
        prop_validated_identifiers_are_safe(&plan)
    });
}

#[test]
fn unsafe_ontology_names_are_backtick_quoted() {
    check(
        0usize..HOSTILE_IDENTS.len(),
        prop_unsafe_ontology_names_are_quoted,
    );
}
