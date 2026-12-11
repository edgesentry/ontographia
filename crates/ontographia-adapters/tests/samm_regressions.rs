//! SAMM adapter regression tests (issue #200 review). Offline and
//! deterministic: inline Turtle only, through the public load entry point.
//! Every test fails on the commit before the fixes, where the adapter
//! claimed files by substring, silently dropped `samm-c:defaultValue` and
//! language tags, skipped declarations no class lists, merged repeated
//! `a` types by triple order, and generated colliding relationship names.

use ontographia_adapters::load_ontology;
use ontographia_adapters::registry::OntologyAdapter;
use ontographia_adapters::samm::SammAdapter;
use ontographia_core::com::ConstraintKind;

/// Neutral example model: standard SAMM 2.1.0 namespaces only.
const HEADER: &str = "\
@prefix : <urn:samm:com.example:1.0.0#> .
@prefix samm: <urn:samm:org.eclipse.esmf.samm:meta-model:2.1.0#> .
@prefix samm-c: <urn:samm:org.eclipse.esmf.samm:characteristic:2.1.0#> .
@prefix xsd: <http://www.w3.org/2001/XMLSchema#> .
";

fn err(ttl: &str) -> String {
    load_ontology(ttl.as_bytes(), Some("model.ttl"))
        .unwrap_err()
        .to_string()
}

/// Detection must come from a triple actually using the meta-model
/// namespace, not from the raw substring: a comment, a string literal or
/// an unused `@prefix` declaration never claims a file.
#[test]
fn detection_requires_samm_use_in_a_triple() {
    // The namespace in a comment and in a string literal: the file keeps
    // the Turtle/OWL adapter and its class.
    let owl_comment = "\
# Mentions urn:samm:org.eclipse.esmf.samm:meta-model:2.1.0# without using it.
@prefix ex: <http://example.org/ontographia/regression#> .
@prefix owl: <http://www.w3.org/2002/07/owl#> .
@prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> .
ex:Product a owl:Class ;
    rdfs:comment \"See urn:samm:org.eclipse.esmf.samm:meta-model:2.1.0# elsewhere.\" .
";
    assert!(!SammAdapter::detect(
        owl_comment.as_bytes(),
        Some("note.owl.ttl")
    ));
    let ont = load_ontology(owl_comment.as_bytes(), Some("note.owl.ttl")).unwrap();
    assert_eq!(ont.source.format.as_deref(), Some("turtle_owl"));
    assert!(ont.classes.iter().any(|c| c.name == "Product"));

    // An unused samm prefix declaration never claims a SHACL file.
    let shacl = "\
@prefix ex: <http://example.org/ontographia/regression#> .
@prefix owl: <http://www.w3.org/2002/07/owl#> .
@prefix sh: <http://www.w3.org/ns/shacl#> .
@prefix samm: <urn:samm:org.eclipse.esmf.samm:meta-model:2.1.0#> .
ex:Person a owl:Class .
_:shape a sh:NodeShape ; sh:targetClass ex:Person .
";
    assert!(!SammAdapter::detect(
        shacl.as_bytes(),
        Some("shape.shacl.ttl")
    ));
    let ont = load_ontology(shacl.as_bytes(), Some("shape.shacl.ttl")).unwrap();
    assert_eq!(ont.source.format.as_deref(), Some("shacl"));
    assert!(ont.classes.iter().any(|c| c.name == "Person"));

    // … and never claims a SKOS file.
    let skos = "\
@prefix ex: <http://example.org/ontographia/regression#> .
@prefix skos: <http://www.w3.org/2004/02/skos/core#> .
@prefix samm: <urn:samm:org.eclipse.esmf.samm:meta-model:2.1.0#> .
ex:ConceptA a skos:Concept ; skos:broader ex:ConceptB .
ex:ConceptB a skos:Concept .
";
    assert!(!SammAdapter::detect(
        skos.as_bytes(),
        Some("vocab.skos.ttl")
    ));
    let ont = load_ontology(skos.as_bytes(), Some("vocab.skos.ttl")).unwrap();
    assert_eq!(ont.source.format.as_deref(), Some("skos"));
    assert!(ont.resolve_class("Concept").is_some());

    // A real aspect model is still detected, whatever the path is.
    let samm_model = format!("{HEADER}:M a samm:Aspect ; samm:properties ( ) .");
    for path in [Some("model.ttl"), Some("model.bin"), None] {
        assert!(SammAdapter::detect(samm_model.as_bytes(), path), "{path:?}");
        let ont = load_ontology(samm_model.as_bytes(), path).unwrap();
        assert_eq!(ont.source.format.as_deref(), Some("samm"), "{path:?}");
        assert!(ont.resolve_class("M").is_some());
    }
}

/// `samm-c:defaultValue` on a characteristic is outside the supported
/// subset: it is rejected naming the characteristic instead of being
/// silently dropped. The same State without it still loads.
#[test]
fn state_default_value_is_rejected() {
    let with_default = format!(
        "{HEADER}\
:Status a samm-c:State ; samm:dataType xsd:string ;
    samm-c:values ( \"NEW\" \"DONE\" ) ;
    samm-c:defaultValue \"NEW\" .
:status a samm:Property ; samm:characteristic :Status .
:M a samm:Aspect ; samm:properties ( :status ) .
"
    );
    let msg = err(&with_default);
    assert!(
        msg.contains("samm-c:defaultValue") && msg.contains("'Status'"),
        "must name the construct and the characteristic: {msg}"
    );

    let without_default = format!(
        "{HEADER}\
:Status a samm-c:State ; samm:dataType xsd:string ;
    samm-c:values ( \"NEW\" \"DONE\" ) .
:status a samm:Property ; samm:characteristic :Status .
:M a samm:Aspect ; samm:properties ( :status ) .
"
    );
    let ont = load_ontology(without_default.as_bytes(), Some("state.ttl")).unwrap();
    let constraint = ont
        .constraints
        .iter()
        .find(|c| c.kind == ConstraintKind::In && c.property.as_deref() == Some("status"))
        .expect("State values kept as allowed values");
    assert_eq!(constraint.value, Some(serde_json::json!(["NEW", "DONE"])));
}

/// Validation covers every declared `samm:Property` and every declared
/// characteristic, including the ones no class lists and the unused ones.
#[test]
fn every_declaration_is_validated_even_unlisted_or_unused() {
    // A property no class lists still needs a characteristic that
    // resolves; its SingleEntity targets an undeclared entity.
    let unlisted = format!(
        "{HEADER}\
:GhostChar a samm-c:SingleEntity ; samm:dataType :Ghost .
:ghost a samm:Property ; samm:characteristic :GhostChar .
:M a samm:Aspect ; samm:properties ( ) .
"
    );
    let msg = err(&unlisted);
    assert!(
        msg.contains("'ghost'") && msg.contains("'Ghost'"),
        "must name the property and the entity: {msg}"
    );

    // A declared characteristic of an unsupported kind fails even when no
    // property uses it.
    let unused = format!(
        "{HEADER}\
:EitherChar a samm-c:Either .
:M a samm:Aspect ; samm:properties ( ) .
"
    );
    let msg = err(&unused);
    assert!(
        msg.contains("samm-c:Either") && msg.contains("'EitherChar'"),
        "must name the construct and the characteristic: {msg}"
    );
}

/// A declaration carrying several `a` types merges deterministically: the
/// specific characteristic kind beats the generic `samm:Characteristic`
/// whatever the statement order, and two different specific kinds are
/// rejected as ambiguous.
#[test]
fn characteristic_type_lists_merge_independently_of_order() {
    let variants = [
        // One statement, both orders.
        format!(
            "{HEADER}\
:E a samm:Characteristic, samm-c:Enumeration ; samm:dataType xsd:string ;
    samm-c:values ( \"A\" \"B\" ) .
:letter a samm:Property ; samm:characteristic :E .
:M a samm:Aspect ; samm:properties ( :letter ) .
"
        ),
        format!(
            "{HEADER}\
:E a samm-c:Enumeration, samm:Characteristic ; samm:dataType xsd:string ;
    samm-c:values ( \"A\" \"B\" ) .
:letter a samm:Property ; samm:characteristic :E .
:M a samm:Aspect ; samm:properties ( :letter ) .
"
        ),
        // Separate statements, both orders.
        format!(
            "{HEADER}\
:E a samm:Characteristic .
:E a samm-c:Enumeration ; samm:dataType xsd:string ;
    samm-c:values ( \"A\" \"B\" ) .
:letter a samm:Property ; samm:characteristic :E .
:M a samm:Aspect ; samm:properties ( :letter ) .
"
        ),
        format!(
            "{HEADER}\
:E a samm-c:Enumeration .
:E a samm:Characteristic ; samm:dataType xsd:string ;
    samm-c:values ( \"A\" \"B\" ) .
:letter a samm:Property ; samm:characteristic :E .
:M a samm:Aspect ; samm:properties ( :letter ) .
"
        ),
    ];
    let parsed: Vec<_> = variants
        .iter()
        .map(|ttl| load_ontology(ttl.as_bytes(), Some("enum.ttl")).unwrap())
        .collect();
    for ont in &parsed[1..] {
        assert_eq!(&parsed[0], ont, "statement order changed the ontology");
    }
    let constraint = parsed[0]
        .constraints
        .iter()
        .find(|c| c.kind == ConstraintKind::In && c.property.as_deref() == Some("letter"))
        .expect("the Enumeration keeps its allowed-values constraint");
    assert_eq!(constraint.value, Some(serde_json::json!(["A", "B"])));

    // Two different specific kinds are ambiguous, whatever the order.
    for (first, second) in [
        ("samm-c:Code", "samm-c:Enumeration"),
        ("samm-c:Enumeration", "samm-c:Code"),
    ] {
        let ambiguous = format!(
            "{HEADER}\
:E a {first}, {second} ; samm:dataType xsd:string .
:letter a samm:Property ; samm:characteristic :E .
:M a samm:Aspect ; samm:properties ( :letter ) .
"
        );
        let msg = err(&ambiguous);
        assert!(
            msg.contains("conflicting characteristic types")
                && msg.contains("samm-c:Code")
                && msg.contains("samm-c:Enumeration"),
            "{first} before {second}: {msg}"
        );
    }
}

/// Relationship names are allocated across the full set: a single-use
/// property named `items_A` reserves that name first, so the shared
/// `items` property cannot collide with it and gets a numeric suffix.
#[test]
fn shared_property_names_never_collide_with_reserved_names() {
    let ttl = format!(
        "{HEADER}\
:Item a samm:Entity ; samm:properties ( ) .
:Items a samm-c:List ; samm:dataType :Item .
:items a samm:Property ; samm:characteristic :Items .
:items_A a samm:Property ; samm:characteristic :Items .
:A a samm:Entity ; samm:properties ( :items ) .
:B a samm:Entity ; samm:properties ( :items :items_A ) .
"
    );
    let ont = load_ontology(ttl.as_bytes(), Some("collide.ttl")).unwrap();
    assert_eq!(ont.relationships.len(), 3, "{:?}", ont.relationship_names());

    // The single-use property keeps its plain name and its endpoints.
    let reserved = ont.resolve_relationship("items_A").unwrap();
    assert_eq!(reserved.from_class.as_deref(), Some("B"));
    assert_eq!(reserved.to_class.as_deref(), Some("Item"));

    // The shared property keeps one distinct edge per source class,
    // suffixed past the reserved name.
    let on_a = ont.resolve_relationship("items_A_2").unwrap();
    assert_eq!(on_a.from_class.as_deref(), Some("A"));
    assert_eq!(on_a.to_class.as_deref(), Some("Item"));
    let on_b = ont.resolve_relationship("items_B").unwrap();
    assert_eq!(on_b.from_class.as_deref(), Some("B"));
    assert_eq!(on_b.to_class.as_deref(), Some("Item"));
}

/// COM cannot hold language tags, so a language-tagged value in
/// `samm-c:values` is rejected naming the characteristic instead of being
/// flattened into a look-alike duplicate. Plain enumerations still load.
#[test]
fn language_tagged_enumeration_values_are_rejected() {
    let tagged = format!(
        "{HEADER}\
:Greeting a samm-c:Enumeration ; samm:dataType xsd:string ;
    samm-c:values ( \"x\"@en \"x\"@de ) .
:greeting a samm:Property ; samm:characteristic :Greeting .
:M a samm:Aspect ; samm:properties ( :greeting ) .
"
    );
    let msg = err(&tagged);
    assert!(
        msg.contains("rdf:langString") && msg.contains("'Greeting'"),
        "must name the datatype and the characteristic: {msg}"
    );

    let plain = format!(
        "{HEADER}\
:Greeting a samm-c:Enumeration ; samm:dataType xsd:string ;
    samm-c:values ( \"YES\" \"NO\" ) .
:greeting a samm:Property ; samm:characteristic :Greeting .
:M a samm:Aspect ; samm:properties ( :greeting ) .
"
    );
    let ont = load_ontology(plain.as_bytes(), Some("enum.ttl")).unwrap();
    let constraint = ont
        .constraints
        .iter()
        .find(|c| c.kind == ConstraintKind::In && c.property.as_deref() == Some("greeting"))
        .expect("plain string enumeration still loads");
    assert_eq!(constraint.value, Some(serde_json::json!(["YES", "NO"])));
}
