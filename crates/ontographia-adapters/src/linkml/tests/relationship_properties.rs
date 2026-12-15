use ontographia_core::com::Datatype;

use crate::registry::load_ontology;

use super::support::{err_msg, load_linkml};

// --- Issue #218: relationship properties in LinkML.

#[test]
fn committed_link_evidence_linkml_example_loads() {
    let yaml = include_str!("../../../../../examples/link_evidence.linkml.yaml");
    let ont = load_ontology(yaml.as_bytes(), Some("link_evidence.linkml.yaml")).unwrap();
    assert_eq!(ont.source.format.as_deref(), Some("linkml"));
    let rel = ont.resolve_relationship("uses").unwrap();
    assert_eq!(rel.from_class.as_deref(), Some("Dataset"));
    assert_eq!(rel.to_class.as_deref(), Some("Robot"));
    assert_eq!(rel.properties.len(), 2);

    let src = ont
        .resolve_relationship_property("uses", "asserting_source")
        .unwrap();
    assert_eq!(src.datatype, Datatype::Iri);
    assert!(src.required);

    let ret = ont
        .resolve_relationship_property("uses", "retrieved_at")
        .unwrap();
    assert_eq!(ret.datatype, Datatype::DateTime);
    assert!(!ret.required);

    assert!(ont.resolve_relationship_property("uses", "nope").is_none());
}

#[test]
fn parses_all_relationship_property_datatypes_and_metadata() {
    let yaml = "\
id: https://example.org/ontographia/bom
name: bom
linkml_version: 1.7.0
default_range: string
classes:
  Assembly:
    slots:
      - has_part
  Part:
    slots:
      - part_number
slots:
  part_number:
    range: string
  has_part:
    range: Part
    annotations:
      relationship_properties:
        asserting_source:
          datatype: iri
          required: true
          slot_uri: ex:assertingSource
          description: Provenance IRI for this BOM link
        quantity:
          range: integer
          required: true
        weight_kg:
          range: float
        critical:
          range: boolean
        effective_date:
          range: date
        updated_at:
          range: datetime
        note: {}
";
    let ont = load_linkml(yaml).unwrap();
    let rel = ont.resolve_relationship("has_part").unwrap();
    assert_eq!(rel.properties.len(), 7);

    let src = ont
        .resolve_relationship_property("has_part", "asserting_source")
        .unwrap();
    assert_eq!(src.datatype, Datatype::Iri);
    assert!(src.required);
    assert_eq!(src.iri.as_deref(), Some("ex:assertingSource"));

    assert_eq!(
        ont.resolve_relationship_property("has_part", "quantity")
            .unwrap()
            .datatype,
        Datatype::Integer
    );
    assert!(
        ont.resolve_relationship_property("has_part", "quantity")
            .unwrap()
            .required
    );
    assert_eq!(
        ont.resolve_relationship_property("has_part", "weight_kg")
            .unwrap()
            .datatype,
        Datatype::Float
    );
    assert_eq!(
        ont.resolve_relationship_property("has_part", "critical")
            .unwrap()
            .datatype,
        Datatype::Boolean
    );
    assert_eq!(
        ont.resolve_relationship_property("has_part", "effective_date")
            .unwrap()
            .datatype,
        Datatype::Date
    );
    assert_eq!(
        ont.resolve_relationship_property("has_part", "updated_at")
            .unwrap()
            .datatype,
        Datatype::DateTime
    );
    let note = ont
        .resolve_relationship_property("has_part", "note")
        .unwrap();
    assert_eq!(note.datatype, Datatype::String);
    assert!(!note.required);
}

#[test]
fn parses_linkml_annotation_object_form() {
    let yaml = "\
id: https://example.org/ontographia/ann-obj
name: ann-obj
linkml_version: 1.7.0
classes:
  Dataset:
    slots:
      - uses
  Robot: {}
slots:
  uses:
    range: Robot
    annotations:
      relationship_properties:
        tag: relationship_properties
        value:
          asserting_source:
            range: uriorcurie
            required: true
          confidence:
            range: double
";
    let ont = load_linkml(yaml).unwrap();
    let src = ont
        .resolve_relationship_property("uses", "asserting_source")
        .unwrap();
    assert_eq!(src.datatype, Datatype::Iri);
    assert!(src.required);
    let conf = ont
        .resolve_relationship_property("uses", "confidence")
        .unwrap();
    assert_eq!(conf.datatype, Datatype::Float);
    assert!(!conf.required);
}

#[test]
fn parses_relationship_properties_via_slot_usage() {
    let yaml = "\
id: https://example.org/ontographia/slot-usage
name: slot-usage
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
              datatype: iri
              required: true
            retrieved_at:
              range: datetime
  Robot: {}
slots:
  uses:
    range: Robot
    annotations:
      relationship_properties:
        asserting_source:
          datatype: string
          required: false
";
    let ont = load_linkml(yaml).unwrap();
    let src = ont
        .resolve_relationship_property("uses", "asserting_source")
        .unwrap();
    assert_eq!(src.datatype, Datatype::Iri);
    assert!(src.required);
    let ret = ont
        .resolve_relationship_property("uses", "retrieved_at")
        .unwrap();
    assert_eq!(ret.datatype, Datatype::DateTime);
}

#[test]
fn parses_relationship_properties_literally_named_value_and_tag() {
    let yaml = "\
id: https://example.org/ontographia/literal-names
name: literal-names
linkml_version: 1.7.0
classes:
  Sensor:
    slots:
      - measures
  Metric: {}
slots:
  measures:
    range: Metric
    annotations:
      relationship_properties:
        value:
          datatype: float
          required: true
        tag:
          datatype: string
";
    let ont = load_linkml(yaml).unwrap();
    let val = ont
        .resolve_relationship_property("measures", "value")
        .unwrap();
    assert_eq!(val.datatype, Datatype::Float);
    assert!(val.required);
    let tag = ont
        .resolve_relationship_property("measures", "tag")
        .unwrap();
    assert_eq!(tag.datatype, Datatype::String);
    assert!(!tag.required);
}

#[test]
fn ignores_unrelated_slot_annotations() {
    let yaml = "\
id: https://example.org/ontographia/other-ann
name: other-ann
linkml_version: 1.7.0
classes:
  Dataset:
    slots:
      - id
      - uses
  Robot: {}
slots:
  id:
    range: string
    annotations:
      display_name: Identifier
      deprecated: false
  uses:
    range: Robot
    annotations:
      display_name: Uses Robot
";
    let ont = load_linkml(yaml).unwrap();
    let rel = ont.resolve_relationship("uses").unwrap();
    assert!(rel.properties.is_empty());
}

#[test]
fn rejects_unknown_datatype_on_relationship_property() {
    let yaml = "\
id: https://example.org/ontographia/bad-dt
name: bad-dt
linkml_version: 1.7.0
classes:
  Dataset:
    slots:
      - uses
  Robot: {}
slots:
  uses:
    range: Robot
    annotations:
      relationship_properties:
        asserting_source:
          datatype: bogus_type
          required: true
";
    let msg = err_msg(yaml);
    assert!(
        msg.contains("unrecognised datatype 'bogus_type' on relationship property 'asserting_source' of slot 'uses'"),
        "{msg}"
    );
}

#[test]
fn rejects_unknown_field_on_relationship_property() {
    let yaml = "\
id: https://example.org/ontographia/bad-field
name: bad-field
linkml_version: 1.7.0
classes:
  Dataset:
    slots:
      - uses
  Robot: {}
slots:
  uses:
    range: Robot
    annotations:
      relationship_properties:
        asserting_source:
          datatype: iri
          bogus_key: 1
";
    let msg = err_msg(yaml);
    assert!(msg.contains("bogus_key"), "{msg}");
}

#[test]
fn rejects_duplicate_relationship_property() {
    let yaml = "\
id: https://example.org/ontographia/dup-rel-prop
name: dup-rel-prop
linkml_version: 1.7.0
classes:
  Dataset:
    slots:
      - uses
  Robot: {}
slots:
  uses:
    range: Robot
    annotations:
      relationship_properties:
        asserting_source:
          datatype: iri
        asserting_source:
          datatype: string
";
    let msg = err_msg(yaml);
    assert!(
        msg.contains("duplicate relationship property 'asserting_source'"),
        "{msg}"
    );
}

#[test]
fn rejects_both_range_and_datatype_on_relationship_property() {
    let yaml = "\
id: https://example.org/ontographia/both-types
name: both-types
linkml_version: 1.7.0
classes:
  Dataset:
    slots:
      - uses
  Robot: {}
slots:
  uses:
    range: Robot
    annotations:
      relationship_properties:
        asserting_source:
          range: uri
          datatype: iri
";
    let msg = err_msg(yaml);
    assert!(
        msg.contains("cannot specify both 'range' and 'datatype'"),
        "{msg}"
    );
}

#[test]
fn rejects_both_slot_uri_and_iri_on_relationship_property() {
    let yaml = "\
id: https://example.org/ontographia/both-iris
name: both-iris
linkml_version: 1.7.0
classes:
  Dataset:
    slots:
      - uses
  Robot: {}
slots:
  uses:
    range: Robot
    annotations:
      relationship_properties:
        asserting_source:
          datatype: iri
          slot_uri: ex:a
          iri: ex:b
";
    let msg = err_msg(yaml);
    assert!(
        msg.contains("cannot specify both 'slot_uri' and 'iri'"),
        "{msg}"
    );
}

#[test]
fn rejects_non_mapping_relationship_properties() {
    for bad in ["\"not-a-map\"", "[asserting_source]", "null"] {
        let yaml = format!(
            "\
id: https://example.org/ontographia/bad-shape
name: bad-shape
linkml_version: 1.7.0
classes:
  Dataset:
    slots:
      - uses
  Robot: {{}}
slots:
  uses:
    range: Robot
    annotations:
      relationship_properties: {bad}
"
        );
        assert!(load_linkml(&yaml).is_err(), "expected error for {bad}");
    }
}

#[test]
fn rejects_relationship_properties_on_non_class_slot() {
    let yaml = "\
id: https://example.org/ontographia/non-class-slot
name: non-class-slot
linkml_version: 1.7.0
classes:
  Dataset:
    slots:
      - id
slots:
  id:
    range: string
    annotations:
      relationship_properties:
        asserting_source:
          datatype: iri
";
    let msg = err_msg(yaml);
    assert!(
        msg.contains("slot 'id' declares relationship_properties, but its range 'string' is not a declared class"),
        "{msg}"
    );
}

#[test]
fn rejects_empty_relationship_property_name() {
    let yaml = "\
id: https://example.org/ontographia/empty-name
name: empty-name
linkml_version: 1.7.0
classes:
  Dataset:
    slots:
      - uses
  Robot: {}
slots:
  uses:
    range: Robot
    annotations:
      relationship_properties:
        \"\":
          datatype: string
";
    let msg = err_msg(yaml);
    assert!(
        msg.contains("relationship property name on slot 'uses' must not be empty"),
        "{msg}"
    );
}

#[test]
fn rejects_non_boolean_required_on_relationship_property() {
    let yaml = "\
id: https://example.org/ontographia/bad-req
name: bad-req
linkml_version: 1.7.0
classes:
  Dataset:
    slots:
      - uses
  Robot: {}
slots:
  uses:
    range: Robot
    annotations:
      relationship_properties:
        asserting_source:
          datatype: iri
          required: \"yes\"
";
    let msg = err_msg(yaml);
    assert!(msg.contains("boolean"), "{msg}");
}

#[test]
fn list_form_annotations_without_relationship_properties_remain_compatible() {
    let yaml = "\
id: https://example.org/ontographia/list-ann
name: list-ann
linkml_version: 1.7.0
classes:
  Dataset:
    slots:
      - id
      - label
      - uses
  Robot: {}
slots:
  id:
    range: string
    annotations:
      - tag: note
        value: x
      - tag: tags
        value: [a, b]
  label:
    range: string
    annotations: null
  uses:
    range: Robot
    annotations: []
";
    let ont = load_linkml(yaml).unwrap();
    assert_eq!(ont.properties.len(), 2);
    let rel = ont.resolve_relationship("uses").unwrap();
    assert!(rel.properties.is_empty());
}

#[test]
fn parses_list_form_relationship_properties_annotation() {
    let yaml = "\
id: https://example.org/ontographia/list-rel-props
name: list-rel-props
linkml_version: 1.7.0
classes:
  Dataset:
    slots:
      - uses
      - cites
  Robot: {}
slots:
  uses:
    range: Robot
    annotations:
      - tag: note
        value: ignore me
      - tag: relationship_properties
        value:
          asserting_source:
            datatype: iri
            required: true
  cites:
    range: Robot
    annotations:
      - value:
          confidence:
            range: float
        tag: relationship_properties
";
    let ont = load_linkml(yaml).unwrap();
    let src = ont
        .resolve_relationship_property("uses", "asserting_source")
        .unwrap();
    assert_eq!(src.datatype, Datatype::Iri);
    assert!(src.required);
    let conf = ont
        .resolve_relationship_property("cites", "confidence")
        .unwrap();
    assert_eq!(conf.datatype, Datatype::Float);
    assert!(!conf.required);
}

#[test]
fn rejects_invalid_list_form_relationship_properties() {
    let dup_yaml = "\
id: https://example.org/ontographia/dup-list-ann
name: dup-list-ann
linkml_version: 1.7.0
classes:
  Dataset:
    slots:
      - uses
  Robot: {}
slots:
  uses:
    range: Robot
    annotations:
      - tag: relationship_properties
        value:
          a: { datatype: string }
      - tag: relationship_properties
        value:
          b: { datatype: string }
";
    assert!(err_msg(dup_yaml).contains("duplicate 'relationship_properties' annotation"));

    let missing_val_yaml = "\
id: https://example.org/ontographia/missing-val-list-ann
name: missing-val-list-ann
linkml_version: 1.7.0
classes:
  Dataset:
    slots:
      - uses
  Robot: {}
slots:
  uses:
    range: Robot
    annotations:
      - tag: relationship_properties
";
    assert!(err_msg(missing_val_yaml).contains("missing 'value'"));
}
