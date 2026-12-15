use ontographia_core::com::Datatype;

use super::support::{err_msg, load_linkml};

#[test]
fn slot_usage_without_relationship_properties_preserves_base_com() {
    let yaml = "\
id: https://example.org/ontographia/slot-usage-compat
name: slot-usage-compat
linkml_version: 1.7.0
classes:
  Dataset:
    slots:
      - code
      - untyped
    slot_usage:
      code:
        range: integer
        required: true
        slot_uri: ex:overriddenCode
      untyped:
        range: Robot
  Robot:
    slot_usage: null
slots:
  code:
    range: string
  untyped: {}
";
    let ont = load_linkml(yaml).unwrap();
    let code = ont
        .properties
        .iter()
        .find(|p| p.owner_class == "Dataset" && p.name == "code")
        .unwrap();
    assert_eq!(code.datatype, Datatype::String);
    assert!(!code.required);
    assert!(code.iri.is_none());
    assert!(ont.relationships.is_empty());
}

#[test]
fn node_property_range_mapping_preserves_base_semantics() {
    let yaml = "\
id: https://example.org/ontographia/node-range-compat
name: node-range-compat
linkml_version: 1.7.0
classes:
  Dataset:
    slots:
      - iri_slot
      - upper_dt
      - uri_slot
      - lower_dt
slots:
  iri_slot:
    range: iri
  upper_dt:
    range: DateTime
  uri_slot:
    range: uri
  lower_dt:
    range: datetime
";
    let ont = load_linkml(yaml).unwrap();
    let dt_of = |name: &str| {
        ont.properties
            .iter()
            .find(|p| p.name == name)
            .unwrap()
            .datatype
            .clone()
    };
    assert_eq!(dt_of("iri_slot"), Datatype::String);
    assert_eq!(dt_of("upper_dt"), Datatype::String);
    assert_eq!(dt_of("uri_slot"), Datatype::Iri);
    assert_eq!(dt_of("lower_dt"), Datatype::DateTime);
}

#[test]
fn slot_usage_merges_relationship_property_fields() {
    let yaml = "\
id: https://example.org/ontographia/slot-usage-merge
name: slot-usage-merge
linkml_version: 1.7.0
classes:
  Dataset:
    slots:
      - uses
    slot_usage:
      uses:
        annotations:
          relationship_properties:
            asserting_source:
              required: true
            confidence:
              datatype: float
  Robot: {}
slots:
  uses:
    range: Robot
    annotations:
      relationship_properties:
        asserting_source:
          datatype: iri
          slot_uri: ex:src
        confidence:
          range: string
          iri: ex:conf
";
    let ont = load_linkml(yaml).unwrap();
    let src = ont
        .resolve_relationship_property("uses", "asserting_source")
        .unwrap();
    assert_eq!(src.datatype, Datatype::Iri);
    assert!(src.required);
    assert_eq!(src.iri.as_deref(), Some("ex:src"));

    let conf = ont
        .resolve_relationship_property("uses", "confidence")
        .unwrap();
    assert_eq!(conf.datatype, Datatype::Float);
    assert!(!conf.required);
    assert_eq!(conf.iri.as_deref(), Some("ex:conf"));
}

#[test]
fn rejects_slot_usage_relationship_properties_on_non_class_slot() {
    let yaml = "\
id: https://example.org/ontographia/slot-usage-non-class
name: slot-usage-non-class
linkml_version: 1.7.0
classes:
  Dataset:
    slots:
      - id
    slot_usage:
      id:
        annotations:
          relationship_properties:
            asserting_source:
              datatype: iri
slots:
  id:
    range: string
";
    let msg = err_msg(yaml);
    assert!(
        msg.contains("slot 'id' declares relationship_properties, but its range 'string' is not a declared class"),
        "{msg}"
    );
}
