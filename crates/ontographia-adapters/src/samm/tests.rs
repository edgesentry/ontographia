//! In-module unit tests for the SAMM adapter.

use super::*;

use ontographia_core::com::{CanonicalOntology, ConstraintKind, Datatype};
use ontographia_core::error::Result;

/// Neutral example model: standard SAMM 2.1.0 namespaces only.
const HEADER: &str = "\
@prefix : <urn:samm:com.example:1.0.0#> .
@prefix samm: <urn:samm:org.eclipse.esmf.samm:meta-model:2.1.0#> .
@prefix samm-c: <urn:samm:org.eclipse.esmf.samm:characteristic:2.1.0#> .
@prefix xsd: <http://www.w3.org/2001/XMLSchema#> .
";

fn parse(ttl: &str) -> Result<CanonicalOntology> {
    SammAdapter::parse(ttl.as_bytes())
}

fn err(ttl: &str) -> String {
    parse(ttl).unwrap_err().to_string()
}

#[test]
fn detect_is_content_based_not_path_based() {
    let ttl = format!("{HEADER}:M a samm:Aspect .");
    // A SAMM file is detected by its content whatever the path is.
    for path in [Some("model.ttl"), Some("model.owl"), None] {
        assert!(SammAdapter::detect(ttl.as_bytes(), path), "{path:?}");
    }
    // A `.ttl` path alone never claims a plain OWL file.
    let owl = "@prefix owl: <http://www.w3.org/2002/07/owl#> .\n\
               ex:Thing a owl:Class .";
    assert!(!SammAdapter::detect(owl.as_bytes(), Some("model.ttl")));
}

#[test]
fn aspect_and_entity_map_to_classes_with_scalar_datatypes() {
    let ttl = format!(
        "{HEADER}\
:code a samm:Property ; samm:characteristic :CodeChar .
:CodeChar a samm-c:Code ; samm:dataType xsd:string .
:flag a samm:Property ; samm:characteristic samm-c:Boolean .
:when a samm:Property ; samm:characteristic samm-c:Timestamp .
:score a samm:Property ; samm:characteristic :DoubleChar .
:DoubleChar a samm:Characteristic ; samm:dataType xsd:double .
:Note a samm:Entity ;
    samm:properties ( :code :flag [ samm:property :when ; samm:optional true ] ) .
:M a samm:Aspect ;
    samm:properties ( :score ) .
"
    );
    let ont = parse(&ttl).unwrap();
    ont.validate_structure().unwrap();
    assert_eq!(ont.source.format.as_deref(), Some("samm"));
    let names: Vec<&str> = ont.classes.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, vec!["Note", "M"]);

    let datatype_of = |class: &str, name: &str| {
        ont.properties
            .iter()
            .find(|p| p.owner_class == class && p.name == name)
            .unwrap_or_else(|| panic!("{class}.{name} missing"))
            .datatype
            .clone()
    };
    assert_eq!(datatype_of("Note", "code"), Datatype::String);
    assert_eq!(datatype_of("Note", "flag"), Datatype::Boolean);
    assert_eq!(datatype_of("Note", "when"), Datatype::DateTime);
    assert_eq!(datatype_of("M", "score"), Datatype::Float);

    let required = |class: &str, name: &str| {
        ont.properties
            .iter()
            .find(|p| p.owner_class == class && p.name == name)
            .unwrap()
            .required
    };
    assert!(required("Note", "code"));
    assert!(
        !required("Note", "when"),
        "samm:optional must relax required"
    );
}

#[test]
fn declaration_level_optional_is_a_fallback() {
    let ttl = format!(
        "{HEADER}\
:tag a samm:Property ; samm:optional true ; samm:characteristic samm-c:Text .
:M a samm:Aspect ; samm:properties ( :tag ) .
"
    );
    let ont = parse(&ttl).unwrap();
    let tag = &ont.properties[0];
    assert_eq!(tag.owner_class, "M");
    assert!(
        !tag.required,
        "declaration samm:optional must relax required"
    );
}

#[test]
fn entity_valued_characteristics_become_relationships() {
    let ttl = format!(
        "{HEADER}\
:Line a samm:Entity ; samm:properties ( ) .
:Single a samm-c:SingleEntity ; samm:dataType :Line .
:Lines a samm-c:List ; samm:dataType :Line .
:ViaElement a samm-c:Collection ; samm-c:elementCharacteristic :Single .
:ViaGeneric a samm:Characteristic ; samm:dataType :Line .
:owner a samm:Property ; samm:characteristic :Single .
:listed a samm:Property ; samm:characteristic :Lines .
:elemented a samm:Property ; samm:characteristic :ViaElement .
:generic a samm:Property ; samm:characteristic :ViaGeneric .

:Doc a samm:Entity ;
    samm:properties ( :owner :listed [ samm:property :elemented ] :generic ) .
"
    );
    let ont = parse(&ttl).unwrap();
    ont.validate_structure().unwrap();
    assert!(ont.properties.is_empty(), "{:?}", ont.properties);
    for name in ["owner", "listed", "elemented", "generic"] {
        let rel = ont
            .relationships
            .iter()
            .find(|r| r.name == name)
            .unwrap_or_else(|| panic!("relationship '{name}' missing"));
        assert_eq!(rel.from_class.as_deref(), Some("Doc"));
        assert_eq!(rel.to_class.as_deref(), Some("Line"));
    }
}

/// A property shared by several classes keeps one edge per source class,
/// named `{property}_{source class}`; a single-use property keeps its
/// plain local name.
#[test]
fn shared_entity_property_is_disambiguated_per_source_class() {
    let ttl = format!(
        "{HEADER}\
:Item a samm:Entity ; samm:properties ( ) .
:Items a samm-c:List ; samm:dataType :Item .
:items a samm:Property ; samm:characteristic :Items .
:onlyHere a samm:Property ; samm:characteristic :Items .
:A a samm:Entity ; samm:properties ( :items ) .
:B a samm:Entity ; samm:properties ( :items :onlyHere ) .
"
    );
    let ont = parse(&ttl).unwrap();
    ont.validate_structure().unwrap();
    let rel = |name: &str| ont.relationships.iter().find(|r| r.name == name);
    assert_eq!(rel("items_A").unwrap().from_class.as_deref(), Some("A"));
    assert_eq!(rel("items_A").unwrap().to_class.as_deref(), Some("Item"));
    assert_eq!(rel("items_B").unwrap().from_class.as_deref(), Some("B"));
    assert!(
        rel("items").is_none(),
        "the bare shared name must not exist"
    );
    assert_eq!(rel("onlyHere").unwrap().from_class.as_deref(), Some("B"));
}

#[test]
fn enumeration_values_become_allowed_values_constraints() {
    let ttl = format!(
        "{HEADER}\
:State a samm-c:Enumeration ; samm:dataType xsd:string ;
    samm-c:values ( \"NEW\" \"DONE\" ) .
:Level a samm-c:Enumeration ; samm:dataType xsd:int ;
    samm-c:values ( \"1\"^^xsd:int \"2\"^^xsd:int ) .
:state a samm:Property ; samm:characteristic :State .
:level a samm:Property ; samm:characteristic :Level .
:M a samm:Aspect ; samm:properties ( :state :level ) .
"
    );
    let ont = parse(&ttl).unwrap();
    ont.validate_structure().unwrap();

    let level = ont
        .properties
        .iter()
        .find(|p| p.name == "level")
        .expect("level property");
    assert_eq!(level.datatype, Datatype::Integer);

    let state = ont
        .constraints
        .iter()
        .find(|c| c.property.as_deref() == Some("state"))
        .expect("state constraint");
    assert_eq!(state.kind, ConstraintKind::In);
    assert_eq!(state.target_class, "M");
    assert_eq!(
        state.value.as_ref().and_then(|v| v.as_array()),
        Some(&vec![serde_json::json!("NEW"), serde_json::json!("DONE")])
    );
    let level_constraint = ont
        .constraints
        .iter()
        .find(|c| c.property.as_deref() == Some("level"))
        .expect("level constraint");
    assert_eq!(
        level_constraint.value.as_ref().and_then(|v| v.as_array()),
        Some(&vec![serde_json::json!(1), serde_json::json!(2)])
    );
}

#[test]
fn operations_are_skipped_and_never_become_classes() {
    let ttl = format!(
        "{HEADER}\
:In a samm:Entity ; samm:properties ( ) .
:InChar a samm-c:SingleEntity ; samm:dataType :In .
:input a samm:Property ; samm:characteristic :InChar .
:output a samm:Property ; samm:characteristic samm-c:Text .
:run a samm:Operation ; samm:input ( :input ) ; samm:output :output .
:M a samm:Aspect ; samm:properties ( ) ; samm:operations ( :run ) .
"
    );
    let ont = parse(&ttl).unwrap();
    ont.validate_structure().unwrap();
    let names: Vec<&str> = ont.classes.iter().map(|c| c.name.as_str()).collect();
    assert!(names.contains(&"M"), "{names:?}");
    assert!(names.contains(&"In"), "{names:?}");
    assert!(
        !names.contains(&"run"),
        "operation leaked as class: {names:?}"
    );
    assert!(
        !ont.relationships.iter().any(|r| r.name == "input"),
        "operation input leaked as relationship"
    );
    assert!(
        !ont.properties
            .iter()
            .any(|p| p.name == "input" || p.name == "output"),
        "operation-only properties leaked"
    );
}

#[test]
fn undeclared_entity_names_property_and_entity() {
    let ttl = format!(
        "{HEADER}\
:GhostChar a samm-c:SingleEntity ; samm:dataType :Ghost .
:ghost a samm:Property ; samm:characteristic :GhostChar .
:M a samm:Aspect ; samm:properties ( :ghost ) .
"
    );
    let msg = err(&ttl);
    assert!(
        msg.contains("'ghost'") && msg.contains("'Ghost'"),
        "must name property and entity: {msg}"
    );
}

#[test]
fn unsupported_characteristics_name_construct_and_property() {
    for (local, construct) in [
        ("Either", "samm-c:Either"),
        ("StructuredValue", "samm-c:StructuredValue"),
        ("Trait", "samm-c:Trait"),
        ("Duration", "samm-c:Duration"),
    ] {
        let ttl = format!(
            "{HEADER}\
:C a samm-c:{local} .
:p a samm:Property ; samm:characteristic :C .
:M a samm:Aspect ; samm:properties ( :p ) .
"
        );
        let msg = err(&ttl);
        assert!(
            msg.contains(construct) && msg.contains("'p'"),
            "{construct}: {msg}"
        );
    }
}

#[test]
fn unknown_samm_c_characteristic_used_directly_fails() {
    let ttl = format!(
        "{HEADER}\
:p a samm:Property ; samm:characteristic samm-c:TimeSeries .
:M a samm:Aspect ; samm:properties ( :p ) .
"
    );
    let msg = err(&ttl);
    assert!(
        msg.contains("samm-c:TimeSeries") && msg.contains("'p'"),
        "{msg}"
    );
}

#[test]
fn abstract_entity_extends_and_events_are_rejected() {
    let cases = [
        (
            format!("{HEADER}:X a samm:AbstractEntity ; samm:properties ( ) ."),
            "samm:AbstractEntity",
        ),
        (
            format!(
                "{HEADER}\
:Base a samm:Entity ; samm:properties ( ) .
:Child a samm:Entity ; samm:extends :Base ; samm:properties ( ) .
"
            ),
            "samm:extends",
        ),
        (
            format!(
                "{HEADER}\
:Ev a samm:Aspect ; samm:properties ( ) ; samm:events ( :sub ) .
:sub a samm:Aspect ; samm:properties ( ) .
"
            ),
            "samm:events",
        ),
    ];
    for (ttl, construct) in cases {
        let msg = err(&ttl);
        assert!(msg.contains(construct), "{construct}: {msg}");
    }
}

#[test]
fn zero_classes_fail() {
    let ttl = format!(
        "{HEADER}\
:p a samm:Property ; samm:characteristic samm-c:Text .
"
    );
    let msg = err(&ttl);
    assert!(msg.contains("no samm:Aspect or samm:Entity"), "{msg}");
}

#[test]
fn malformed_turtle_fails() {
    let msg = err("@prefix broken");
    assert!(msg.starts_with("parse error"), "{msg}");
}

#[test]
fn declaration_faults_are_loud() {
    // Class lists an undeclared property.
    let ttl = format!("{HEADER}:M a samm:Aspect ; samm:properties ( :ghost ) .");
    assert!(err(&ttl).contains("not a declared samm:Property"));

    // Used property without a characteristic.
    let ttl = format!(
        "{HEADER}\
:p a samm:Property .
:M a samm:Aspect ; samm:properties ( :p ) .
"
    );
    assert!(err(&ttl).contains("'p' has no samm:characteristic"));

    // Characteristic that is never declared.
    let ttl = format!(
        "{HEADER}\
:p a samm:Property ; samm:characteristic :Missing .
:M a samm:Aspect ; samm:properties ( :p ) .
"
    );
    assert!(err(&ttl).contains("'Missing' which is not declared"));

    // Enumeration without an xsd/rdf dataType.
    let ttl = format!(
        "{HEADER}\
:E a samm-c:Enumeration ; samm-c:values ( \"A\" ) .
:p a samm:Property ; samm:characteristic :E .
:M a samm:Aspect ; samm:properties ( :p ) .
"
    );
    assert!(err(&ttl).contains("'E' (used by samm:Property 'p') has no samm:dataType"));

    // A single-valued predicate declared twice with different values.
    let ttl = format!(
        "{HEADER}\
:A a samm:Entity ; samm:properties ( ) .
:B a samm:Entity ; samm:properties ( ) .
:p a samm:Property ; samm:characteristic :C .
:C a samm:Characteristic ; samm:dataType :A, :B .
:M a samm:Aspect ; samm:properties ( :p ) .
"
    );
    assert!(err(&ttl).contains("'C' declares samm:dataType more than once"));
}

#[test]
fn collection_of_scalars_stays_one_property() {
    let ttl = format!(
        "{HEADER}\
:Tags a samm-c:List ; samm:dataType xsd:string .
:tags a samm:Property ; samm:characteristic :Tags .
:M a samm:Aspect ; samm:properties ( :tags ) .
"
    );
    let ont = parse(&ttl).unwrap();
    ont.validate_structure().unwrap();
    assert!(ont.relationships.is_empty());
    let tags = &ont.properties[0];
    assert_eq!(tags.name, "tags");
    assert_eq!(tags.datatype, Datatype::String);
}
