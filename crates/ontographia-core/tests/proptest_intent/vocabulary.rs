// Property: ontology vocabulary only.
//
// A `ValidatedIntent` uses only classes, relationships and properties the
// ontology declares (inherited properties included), and an Intent that renames
// one of them to something undeclared is rejected.

use ontographia_core::intent::Intent;
use ontographia_core::validate::validate_intent;
use proptest::prelude::*;

use crate::model::{build_intent, class_name, rel_name, Model};
use crate::support::{arb_plan, config, Picker, Plan};

const UNDECLARED: &str = "Undeclared_vocab";

pub fn json(intent: &Intent) -> String {
    serde_json::to_string(intent).expect("an Intent serialises")
}

fn class_of_alias(intent: &Intent, alias: &str) -> Option<String> {
    if intent.start.alias == alias {
        return Some(intent.start.class.clone());
    }
    intent
        .traverse
        .iter()
        .find(|s| s.to.alias == alias)
        .map(|s| s.to.class.clone())
}

/// A place in an Intent that names a class, relationship or property.
#[derive(Debug, Clone, Copy)]
enum Site {
    StartClass,
    Rel(usize),
    ToClass(usize),
    FilterProperty(usize),
    ReturnProperty(usize),
    SubStartClass(usize),
    SubRel(usize, usize),
    SubToClass(usize, usize),
    SubFilterProperty(usize, usize),
}

#[derive(Clone, Copy)]
enum Kind {
    Class,
    Rel,
    Property,
}

fn sites(intent: &Intent) -> Vec<Site> {
    let mut out = vec![Site::StartClass];
    for i in 0..intent.traverse.len() {
        out.push(Site::Rel(i));
        out.push(Site::ToClass(i));
    }
    for i in 0..intent.filter.len() {
        out.push(Site::FilterProperty(i));
    }
    for (i, r) in intent.r#return.iter().enumerate() {
        if r.property.is_some() {
            out.push(Site::ReturnProperty(i));
        }
    }
    for (i, sub) in intent.not_exists.iter().enumerate() {
        out.push(Site::SubStartClass(i));
        for j in 0..sub.traverse.len() {
            out.push(Site::SubRel(i, j));
            out.push(Site::SubToClass(i, j));
        }
        for j in 0..sub.filter.len() {
            out.push(Site::SubFilterProperty(i, j));
        }
    }
    out
}

fn kind_of(site: Site) -> Kind {
    match site {
        Site::StartClass | Site::ToClass(_) | Site::SubStartClass(_) | Site::SubToClass(..) => {
            Kind::Class
        }
        Site::Rel(_) | Site::SubRel(..) => Kind::Rel,
        _ => Kind::Property,
    }
}

fn rename(intent: &mut Intent, site: Site, to: String) {
    match site {
        Site::StartClass => intent.start.class = to,
        Site::Rel(i) => intent.traverse[i].relationship = to,
        Site::ToClass(i) => intent.traverse[i].to.class = to,
        Site::FilterProperty(i) => intent.filter[i].property = to,
        Site::ReturnProperty(i) => intent.r#return[i].property = Some(to),
        Site::SubStartClass(i) => intent.not_exists[i].start.class = to,
        Site::SubRel(i, j) => intent.not_exists[i].traverse[j].relationship = to,
        Site::SubToClass(i, j) => intent.not_exists[i].traverse[j].to.class = to,
        Site::SubFilterProperty(i, j) => intent.not_exists[i].filter[j].property = to,
    }
}

fn prop_validated_uses_declared_vocabulary(plan: &Plan) -> Result<(), TestCaseError> {
    let mut p = Picker::new(&plan.picks);
    let model = Model::from_picker(&mut p);
    let ontology = model.ontology();
    let intent = build_intent(&model, &mut p, &plan.values, false);
    let validated = validate_intent(&ontology, intent.clone()).map_err(|e| {
        TestCaseError::fail(format!("valid Intent rejected: {e}: {}", json(&intent)))
    })?;
    let v = validated.intent();
    prop_assert_eq!(v, &intent);

    prop_assert!(ontology.resolve_class(&v.start.class).is_some());
    for s in &v.traverse {
        prop_assert!(ontology.resolve_relationship(&s.relationship).is_some());
        prop_assert!(ontology.resolve_class(&s.to.class).is_some());
    }
    for f in &v.filter {
        let class = class_of_alias(v, &f.alias).expect("filter alias is in the main pattern");
        prop_assert!(
            ontology.resolve_property(&class, &f.property).is_some(),
            "{}.{} is not declared",
            class,
            f.property
        );
    }
    for r in &v.r#return {
        if let Some(property) = &r.property {
            let class = class_of_alias(v, &r.alias).expect("return alias is in the main pattern");
            prop_assert!(ontology.resolve_property(&class, property).is_some());
        }
    }
    for sub in &v.not_exists {
        prop_assert!(ontology.resolve_class(&sub.start.class).is_some());
        for s in &sub.traverse {
            prop_assert!(ontology.resolve_relationship(&s.relationship).is_some());
            prop_assert!(ontology.resolve_class(&s.to.class).is_some());
        }
        for f in &sub.filter {
            let class = std::iter::once(&sub.start)
                .chain(sub.traverse.iter().map(|s| &s.to))
                .find(|n| n.alias == f.alias)
                .map(|n| n.class.clone())
                .expect("sub-pattern filter alias is bound in the sub-pattern");
            prop_assert!(ontology.resolve_property(&class, &f.property).is_some());
        }
    }
    Ok(())
}

fn prop_undeclared_name_is_rejected(plan: &Plan) -> Result<(), TestCaseError> {
    let mut p = Picker::new(&plan.picks);
    let model = Model::from_picker(&mut p);
    let ontology = model.ontology();
    let intent = build_intent(&model, &mut p, &plan.values, false);
    prop_assert!(validate_intent(&ontology, intent.clone()).is_ok());

    let all = sites(&intent);
    let site = all[p.pick(all.len())];
    // Either an identifier nothing declares, or a name the ontology declares
    // for a different kind of thing (a class used as a relationship, ...).
    let replacement = match (p.pick(2), kind_of(site)) {
        (0, _) => UNDECLARED.to_string(),
        (_, Kind::Class) => rel_name(0),
        (_, Kind::Rel | Kind::Property) => class_name(0),
    };
    let mut mutated = intent;
    rename(&mut mutated, site, replacement);
    match validate_intent(&ontology, mutated.clone()) {
        Ok(_) => Err(TestCaseError::fail(format!(
            "accepted a rename at {site:?}: {}",
            json(&mutated)
        ))),
        Err(e) => {
            prop_assert!(e.to_string().contains("unknown"), "{e}");
            Ok(())
        }
    }
}

proptest! {
    #![proptest_config(config())]

    #[test]
    fn validated_intent_uses_only_declared_vocabulary(plan in arb_plan()) {
        prop_validated_uses_declared_vocabulary(&plan)?;
    }

    #[test]
    fn undeclared_vocabulary_is_rejected(plan in arb_plan()) {
        prop_undeclared_name_is_rejected(&plan)?;
    }
}
