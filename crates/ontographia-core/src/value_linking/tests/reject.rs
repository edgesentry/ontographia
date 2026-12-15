use super::{ontology, so101_on_label, FakeLookup};
use crate::value_linking::{link_values, ValueCandidate};

#[test]
fn ambiguous_identifier_count_is_rejected_with_candidates() {
    let lookup = FakeLookup::default().with_count("Robot", "id", 2);
    let err = link_values(&ontology(), so101_on_label(), &lookup).unwrap_err();
    assert_eq!(err.code, "value_ambiguous");
    assert_eq!(
        err.candidates,
        vec![ValueCandidate {
            class: "Robot".into(),
            property: "id".into(),
            count: 2,
        }]
    );
    let filter = err.filter.unwrap();
    assert_eq!(filter.alias, "r");
    assert_eq!(filter.class, "Robot");
    assert_eq!(filter.property, "label");
    assert_eq!(filter.value, "SO-101");
}

#[test]
fn identifier_and_other_property_match_is_ambiguous() {
    let lookup = FakeLookup::default()
        .with_count("Robot", "id", 1)
        .with_count("Robot", "nickname", 1);
    let err = link_values(&ontology(), so101_on_label(), &lookup).unwrap_err();
    assert_eq!(err.code, "value_ambiguous");
    assert_eq!(
        err.candidates,
        vec![
            ValueCandidate {
                class: "Robot".into(),
                property: "id".into(),
                count: 1,
            },
            ValueCandidate {
                class: "Robot".into(),
                property: "nickname".into(),
                count: 1,
            },
        ]
    );
}

#[test]
fn absent_value_is_rejected_with_empty_candidates() {
    let lookup = FakeLookup::default();
    let err = link_values(&ontology(), so101_on_label(), &lookup).unwrap_err();
    assert_eq!(err.code, "value_not_found");
    assert!(err.candidates.is_empty());
}
