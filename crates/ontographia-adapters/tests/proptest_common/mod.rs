#![allow(dead_code)]

use ontographia_adapters::load_ontology;
use ontographia_core::com::CanonicalOntology;
use ontographia_core::error::Result;
use proptest::prelude::*;
use proptest::test_runner::{Config, RngAlgorithm, RngSeed, TestCaseError, TestRunner};
use std::collections::HashSet;

pub const CASES: u32 = 128;

pub fn config(seed: u64) -> Config {
    Config {
        cases: CASES,
        rng_algorithm: RngAlgorithm::ChaCha,
        rng_seed: RngSeed::Fixed(seed),
        failure_persistence: None,
        max_shrink_iters: 512,
        max_shrink_time: 10_000,
        max_local_rejects: 65_536,
        max_global_rejects: 1024,
        max_flat_map_regens: 1_000_000,
        max_default_size_range: 100,
        verbose: 0,
        ..Config::default()
    }
}

/// Run `test` on values drawn from `strategy` with a pinned seed and budget.
pub fn check<S: Strategy>(
    seed: u64,
    strategy: S,
    test: impl Fn(S::Value) -> std::result::Result<(), TestCaseError>,
) {
    if let Err(failure) = TestRunner::new(config(seed)).run(&strategy, test) {
        panic!("{failure}");
    }
}

/// Verify that `ont` is structurally closed and self-consistent:
/// - `validate_structure()` passes (unique classes, rels, rel-props, class-props;
///   all class references resolve).
/// - Independently re-derives (without relying on `validate_structure()`) that
///   every class's `super_classes`, every relationship's `from_class`/`to_class`,
///   every property's `owner_class`, and every constraint's `target_class` names
///   a declared class, and that relationship names, relationship property names,
///   and `(owner_class, property)` pairs are unique.
/// - Every relationship property has a non-empty name.
pub fn assert_closed_and_consistent(
    ont: &CanonicalOntology,
) -> std::result::Result<(), TestCaseError> {
    ont.validate_structure()
        .map_err(|e| TestCaseError::fail(format!("validate_structure failed: {e}")))?;

    let declared: HashSet<&str> = ont.classes.iter().map(|c| c.name.as_str()).collect();
    prop_assert_eq!(declared.len(), ont.classes.len());

    for class in &ont.classes {
        for parent in &class.super_classes {
            prop_assert!(
                declared.contains(parent.as_str()),
                "class '{}' references undeclared super_class '{}'",
                class.name,
                parent
            );
        }
    }

    let mut rel_names = HashSet::new();
    for rel in &ont.relationships {
        prop_assert!(
            rel_names.insert(rel.name.as_str()),
            "duplicate relationship '{}'",
            rel.name
        );
        if let Some(from) = &rel.from_class {
            prop_assert!(
                declared.contains(from.as_str()),
                "relationship '{}' references undeclared from_class '{}'",
                rel.name,
                from
            );
        }
        if let Some(to) = &rel.to_class {
            prop_assert!(
                declared.contains(to.as_str()),
                "relationship '{}' references undeclared to_class '{}'",
                rel.name,
                to
            );
        }
        let mut rel_prop_names = HashSet::new();
        for prop in &rel.properties {
            prop_assert!(
                !prop.name.trim().is_empty(),
                "empty property name on relationship '{}'",
                rel.name
            );
            prop_assert!(
                rel_prop_names.insert(prop.name.as_str()),
                "duplicate property '{}' on relationship '{}'",
                prop.name,
                rel.name
            );
        }
    }

    let mut owned_props = HashSet::new();
    for prop in &ont.properties {
        prop_assert!(
            declared.contains(prop.owner_class.as_str()),
            "property '{}' references undeclared owner_class '{}'",
            prop.name,
            prop.owner_class
        );
        prop_assert!(
            owned_props.insert((prop.owner_class.as_str(), prop.name.as_str())),
            "duplicate property '{}' on class '{}'",
            prop.name,
            prop.owner_class
        );
    }

    for c in &ont.constraints {
        prop_assert!(
            declared.contains(c.target_class.as_str()),
            "constraint targets undeclared class '{}'",
            c.target_class
        );
    }

    Ok(())
}

/// Verify that inheritance/graph traversal operations terminate and stay
/// within declared classes even on cyclic inheritance graphs.
pub fn assert_cyclic_terminates(ont: &CanonicalOntology) -> std::result::Result<(), TestCaseError> {
    let declared: HashSet<&str> = ont.classes.iter().map(|c| c.name.as_str()).collect();
    for c in &ont.classes {
        let ancestors = ont.ancestor_classes(&c.name);
        prop_assert!(ancestors.contains(&c.name));
        let unique_ancestors: HashSet<&str> = ancestors.iter().map(String::as_str).collect();
        prop_assert_eq!(unique_ancestors.len(), ancestors.len());
        for a in &ancestors {
            prop_assert!(declared.contains(a.as_str()));
        }

        let expanded = ont.expand_class(&c.name);
        prop_assert!(expanded.contains(&c.name));
        let unique_expanded: HashSet<&str> = expanded.iter().map(String::as_str).collect();
        prop_assert_eq!(unique_expanded.len(), expanded.len());
        for e in &expanded {
            prop_assert!(declared.contains(e.as_str()));
        }

        let _ = ont.properties_for_class(&c.name);
        for other in &ont.classes {
            let _ = ont.is_subclass_of(&c.name, &other.name);
        }
    }
    Ok(())
}

/// Verify that repeated loads through both `load_ontology` and `parse_fn`
/// produce identical COM output.
pub fn assert_deterministic(
    bytes: &[u8],
    path_hint: Option<&str>,
    parse_fn: impl Fn(&[u8]) -> Result<CanonicalOntology>,
) -> std::result::Result<CanonicalOntology, TestCaseError> {
    let first = load_ontology(bytes, path_hint)
        .map_err(|e| TestCaseError::fail(format!("first load_ontology failed: {e}")))?;
    let second = load_ontology(bytes, path_hint)
        .map_err(|e| TestCaseError::fail(format!("second load_ontology failed: {e}")))?;
    prop_assert_eq!(&first, &second, "load_ontology is not deterministic");

    let parsed_first = parse_fn(bytes)
        .map_err(|e| TestCaseError::fail(format!("first adapter parse failed: {e}")))?;
    let parsed_second = parse_fn(bytes)
        .map_err(|e| TestCaseError::fail(format!("second adapter parse failed: {e}")))?;
    prop_assert_eq!(
        &parsed_first,
        &parsed_second,
        "adapter parse is not deterministic"
    );

    Ok(first)
}

/// Truncate `text` at a char boundary determined by `cut_seed` and append `noise`.
pub fn truncate_and_corrupt(text: &str, cut_seed: u16, noise: &str) -> String {
    let mut chars: Vec<char> = text.chars().collect();
    let cut = usize::from(cut_seed) % (chars.len() + 1);
    chars.truncate(cut);
    chars.extend(noise.chars());
    chars.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use ontographia_core::com::{
        ClassDef, Datatype, NamespaceMap, PropertyDef, RelDef, RelDirection, SourceMetadata,
    };

    fn base_ont() -> CanonicalOntology {
        CanonicalOntology {
            classes: vec![ClassDef {
                name: "A".into(),
                iri: None,
                super_classes: vec![],
                description: None,
                irdi: None,
                exact_mappings: vec![],
            }],
            relationships: vec![],
            properties: vec![],
            constraints: vec![],
            namespaces: NamespaceMap::new(),
            source: SourceMetadata::default(),
        }
    }

    #[test]
    fn assert_closed_rejects_undeclared_references_independently() {
        let mut bad_from = base_ont();
        bad_from.relationships.push(RelDef {
            name: "r".into(),
            iri: None,
            from_class: Some("Ghost".into()),
            to_class: Some("A".into()),
            direction: RelDirection::Out,
            properties: vec![],
        });
        assert!(assert_closed_and_consistent(&bad_from).is_err());

        let mut bad_to = base_ont();
        bad_to.relationships.push(RelDef {
            name: "r".into(),
            iri: None,
            from_class: Some("A".into()),
            to_class: Some("Ghost".into()),
            direction: RelDirection::Out,
            properties: vec![],
        });
        assert!(assert_closed_and_consistent(&bad_to).is_err());

        let mut bad_owner = base_ont();
        bad_owner.properties.push(PropertyDef {
            name: "p".into(),
            iri: None,
            owner_class: "Ghost".into(),
            datatype: Datatype::String,
            required: false,
            unique: false,
            identifier: false,
            unit: None,
            irdi: None,
            exact_mappings: vec![],
        });
        assert!(assert_closed_and_consistent(&bad_owner).is_err());

        let mut bad_super = base_ont();
        bad_super.classes[0].super_classes.push("Ghost".into());
        assert!(assert_closed_and_consistent(&bad_super).is_err());
    }
}
