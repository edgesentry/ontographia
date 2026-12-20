use ontographia_adapters::json_schema::JsonSchemaAdapter;
use ontographia_adapters::registry::{load_ontology, OntologyAdapter};
use ontographia_core::com::{ConstraintKind, Datatype};

#[test]
fn loads_lplm_minimal_fixture_with_metadata_and_constraints() {
    let bytes = include_bytes!("fixtures/lplm_minimal.schema.json");
    let ont = load_ontology(bytes, Some("lplm_minimal.schema.json")).unwrap();
    assert_eq!(ont.source.format.as_deref(), Some("json_schema"));
    assert_eq!(ont.classes.len(), 4);

    let item = ont.resolve_class("ProductionItem").unwrap();
    assert_eq!(item.irdi.as_deref(), Some("0173-1#01-LPLM0001#001"));
    assert_eq!(
        item.exact_mappings,
        vec!["https://example.org/vocab/ProductionItem".to_string()]
    );

    let mass = ont.resolve_property("ProductionItem", "mass").unwrap();
    assert_eq!(mass.datatype, Datatype::Float);
    let unit = mass.unit.as_ref().unwrap();
    assert_eq!(unit.ucum_code.as_deref(), Some("kg"));
    assert_eq!(
        unit.qudt_uri.as_deref(),
        Some("http://qudt.org/vocab/unit/KiloGM")
    );

    let step_time = ont
        .resolve_property("ProductionStep", "cycle_time")
        .unwrap();
    assert_eq!(
        step_time.unit.as_ref().and_then(|u| u.ucum_code.as_deref()),
        Some("s")
    );

    let eff = ont
        .resolve_property("ItemConfiguration", "effective_date")
        .unwrap();
    assert_eq!(eff.datatype, Datatype::Date);

    assert!(
        ont.resolve_property("ProductionItem", "item_id")
            .unwrap()
            .required
    );
    assert!(
        !ont.resolve_property("ProductionItem", "mass")
            .unwrap()
            .required
    );

    assert!(ont.constraints.iter().any(|c| {
        c.kind == ConstraintKind::In
            && c.target_class == "ProductionItem"
            && c.property.as_deref() == Some("lifecycle_state")
    }));

    assert_eq!(ont.relationships.len(), 2);
    assert_eq!(
        ont.resolve_relationship("configuration")
            .unwrap()
            .to_class
            .as_deref(),
        Some("ItemConfiguration")
    );
    assert_eq!(
        ont.resolve_relationship("steps")
            .unwrap()
            .to_class
            .as_deref(),
        Some("ProductionStep")
    );

    let j1 = serde_json::to_string(&ont).unwrap();
    let ont2 = load_ontology(bytes, Some("lplm_minimal.schema.json")).unwrap();
    let j2 = serde_json::to_string(&ont2).unwrap();
    assert_eq!(j1, j2);
}

#[test]
fn empty_metadata_fields_are_omitted_from_json() {
    let json = r##"{ "$defs": { "Box": { "type": "object", "properties": { "name": { "type": "string" } } } } }"##;
    let ont = load_ontology(json.as_bytes(), Some("box.schema.json")).unwrap();
    let serialized = serde_json::to_string(&ont).unwrap();
    assert!(!serialized.contains("\"unit\""), "{serialized}");
    assert!(!serialized.contains("\"irdi\""), "{serialized}");
    assert!(!serialized.contains("\"exact_mappings\""), "{serialized}");
}

#[test]
fn loads_aas_submodel_minimal_fixture() {
    let bytes = include_bytes!("fixtures/aas_submodel_minimal.schema.json");
    let ont = load_ontology(bytes, Some("aas_submodel_minimal.schema.json")).unwrap();
    assert_eq!(ont.classes.len(), 2);

    let nominal = ont
        .resolve_property("TechnicalData", "nominal_length")
        .unwrap();
    assert_eq!(nominal.irdi.as_deref(), Some("0173-1#02-SYNTH011#001"));
    assert_eq!(
        nominal.exact_mappings,
        vec!["https://example.org/vocab/length".to_string()]
    );
    let unit = nominal.unit.as_ref().unwrap();
    assert_eq!(
        unit.qudt_uri.as_deref(),
        Some("http://qudt.org/vocab/unit/MilliM")
    );
    assert_eq!(unit.ucum_code.as_deref(), Some("mm"));
}

#[test]
fn json_schema_detect_never_claims_jsonld() {
    let jsonld = include_bytes!("../../../examples/manufacturing.jsonld");
    assert!(!JsonSchemaAdapter::detect(
        jsonld,
        Some("manufacturing.jsonld")
    ));
    let ont = load_ontology(jsonld, Some("manufacturing.jsonld")).unwrap();
    assert_eq!(ont.source.format.as_deref(), Some("jsonld"));
}

#[test]
fn json_schema_rejects_unsupported_keywords_and_bad_refs() {
    let cases = [
        (
            "allOf",
            r##"{ "$defs": { "A": { "allOf": [{}] } } }"##,
            "#/$defs/A/allOf",
        ),
        (
            "anyOf",
            r##"{ "$defs": { "A": { "type": "object", "properties": { "x": { "anyOf": [] } } } } }"##,
            "#/$defs/A/properties/x/anyOf",
        ),
        (
            "oneOf",
            r##"{ "$defs": { "A": { "oneOf": [] } } }"##,
            "#/$defs/A/oneOf",
        ),
        (
            "not",
            r##"{ "$defs": { "A": { "not": {} } } }"##,
            "#/$defs/A/not",
        ),
        (
            "patternProperties",
            r##"{ "$defs": { "A": { "type": "object", "patternProperties": {} } } }"##,
            "#/$defs/A/patternProperties",
        ),
        (
            "schema additionalProperties",
            r##"{ "$defs": { "A": { "type": "object", "additionalProperties": { "type": "string" } } } }"##,
            "#/$defs/A/additionalProperties",
        ),
        (
            "external $ref",
            r##"{ "$defs": { "A": { "type": "object", "properties": { "b": { "$ref": "https://example.org/other.schema.json#/$defs/B" } } } } }"##,
            "external or unsupported '$ref'",
        ),
        (
            "undeclared $ref",
            r##"{ "$defs": { "A": { "type": "object", "properties": { "b": { "$ref": "#/$defs/Missing" } } } } }"##,
            "undeclared '$ref' target 'Missing'",
        ),
        (
            "required missing property",
            r##"{ "$defs": { "A": { "type": "object", "properties": { "id": { "type": "string" } }, "required": ["ghost"] } } }"##,
            "required references undeclared property 'ghost'",
        ),
        (
            "invalid x-irdi whitespace",
            r##"{ "$defs": { "A": { "type": "object", "x-irdi": "bad irdi" } } }"##,
            "invalid 'x-irdi'",
        ),
        (
            "invalid x-ucum-code empty",
            r##"{ "$defs": { "A": { "type": "object", "properties": { "len": { "type": "number", "x-ucum-code": "" } } } } }"##,
            "invalid 'x-ucum-code'",
        ),
    ];

    for (label, json, expected) in cases {
        let err = load_ontology(json.as_bytes(), Some("bad.schema.json")).unwrap_err();
        let msg = err.to_string();
        assert!(
            msg.contains(expected),
            "{label}: expected '{expected}' in '{msg}'"
        );
    }
}

#[test]
fn linkml_projects_unit_irdi_and_exact_mappings() {
    let yaml = r#"
id: https://example.org/ont
name: unit-test
prefixes:
  ex: https://example.org/
  linkml: https://w3id.org/linkml/
classes:
  Part:
    exact_mappings:
      - https://example.org/vocab/Part
    annotations:
      irdi: "0173-1#01-LINKML01#001"
    slots:
      - length
slots:
  length:
    range: float
    required: true
    exact_mappings:
      - https://example.org/vocab/length
    unit:
      ucum_code: mm
      annotations:
        qudt_uri: http://qudt.org/vocab/unit/MilliM
    annotations:
      - tag: irdi
        value: "0173-1#02-LINKML02#001"
"#;
    let ont = load_ontology(yaml.as_bytes(), Some("unit.linkml.yaml")).unwrap();
    let cls = ont.resolve_class("Part").unwrap();
    assert_eq!(cls.irdi.as_deref(), Some("0173-1#01-LINKML01#001"));
    assert_eq!(
        cls.exact_mappings,
        vec!["https://example.org/vocab/Part".to_string()]
    );

    let prop = ont.resolve_property("Part", "length").unwrap();
    assert_eq!(prop.irdi.as_deref(), Some("0173-1#02-LINKML02#001"));
    assert_eq!(
        prop.exact_mappings,
        vec!["https://example.org/vocab/length".to_string()]
    );
    let unit = prop.unit.as_ref().unwrap();
    assert_eq!(unit.ucum_code.as_deref(), Some("mm"));
    assert_eq!(
        unit.qudt_uri.as_deref(),
        Some("http://qudt.org/vocab/unit/MilliM")
    );
}

#[test]
fn samm_unit_reference_projects_unit_iri() {
    let ttl = r#"
@prefix samm: <urn:samm:org.eclipse.esmf.samm:meta-model:2.1.0#> .
@prefix samm-c: <urn:samm:org.eclipse.esmf.samm:characteristic:2.1.0#> .
@prefix ex: <urn:samm:org.example:1.0.0#> .

ex:Specimen a samm:Aspect ;
    samm:properties ( ex:lengthUnit ) .

ex:lengthUnit a samm:Property ;
    samm:characteristic ex:MillimeterRef .

ex:MillimeterRef a samm-c:UnitReference ;
    samm-c:unit <http://qudt.org/vocab/unit/MilliM> .
"#;
    let ont = load_ontology(ttl.as_bytes(), Some("specimen.ttl")).unwrap();
    let prop = ont.resolve_property("Specimen", "lengthUnit").unwrap();
    assert_eq!(prop.datatype, Datatype::Iri);
    assert_eq!(
        prop.unit.as_ref().and_then(|u| u.qudt_uri.as_deref()),
        Some("http://qudt.org/vocab/unit/MilliM")
    );
}
