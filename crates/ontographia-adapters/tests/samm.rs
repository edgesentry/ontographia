//! SAMM Aspect Model integration tests (issue #200). Offline, deterministic,
//! committed fixtures. Every test fails on `main`, where a SAMM `.ttl` is
//! claimed by the Turtle/OWL adapter and loads as 0 classes / 0
//! relationships.

use std::path::PathBuf;

use ontographia_adapters::load_ontology;
use ontographia_adapters::load_ontology_from_path;
use ontographia_adapters::registry::OntologyAdapter;
use ontographia_adapters::samm::SammAdapter;
use ontographia_core::com::ConstraintKind;
use ontographia_core::emit::Dialect;
use ontographia_core::engine::Engine;

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/samm")
        .join(name)
}

fn uasl_engine() -> Engine {
    Engine::new(load_ontology_from_path(fixture("UASL_AspectModel.ttl")).unwrap())
}

#[test]
fn uasl_aspect_model_loads_as_samm() {
    let ont = load_ontology_from_path(fixture("UASL_AspectModel.ttl")).unwrap();
    assert_eq!(ont.source.format.as_deref(), Some("samm"));
    assert_eq!(ont.classes.len(), 43, "{:?}", ont.class_names());
    assert_eq!(ont.relationships.len(), 33);
    assert_eq!(ont.properties.len(), 266);

    for name in [
        "UaslService",
        "UaslEntity",
        "UaslPointEntity",
        "PriceInfoEntity",
    ] {
        assert!(ont.resolve_class(name).is_some(), "{name}");
    }

    // Entity-valued properties exist and keep their endpoints.
    let uasl_points = ont.resolve_relationship("uaslPoints").unwrap();
    assert_eq!(uasl_points.from_class.as_deref(), Some("UaslEntity"));
    assert_eq!(uasl_points.to_class.as_deref(), Some("UaslPointEntity"));

    // Datatypes and samm:optional survive the mapping.
    let uasl_id = ont
        .properties
        .iter()
        .find(|p| p.owner_class == "UaslEntity" && p.name == "uaslId")
        .unwrap();
    assert_eq!(uasl_id.datatype, ontographia_core::com::Datatype::String);
    assert!(!uasl_id.required, "the item says samm:optional true");
    let port_id = ont
        .properties
        .iter()
        .find(|p| p.owner_class == "PortInputEntity" && p.name == "portId")
        .unwrap();
    assert!(port_id.required, "a plain property item stays required");

    // Enumeration values are kept as allowed-values constraints.
    let status = ont
        .constraints
        .iter()
        .find(|c| {
            c.kind == ConstraintKind::In
                && c.target_class == "CreateUaslReservationsResponseEntity"
                && c.property.as_deref() == Some("status")
        })
        .unwrap();
    assert_eq!(
        status.value,
        Some(serde_json::json!([
            "PENDING",
            "RESERVED",
            "CANCELED",
            "RESCINDED"
        ]))
    );
    let usage_type = ont
        .constraints
        .iter()
        .find(|c| {
            c.kind == ConstraintKind::In
                && c.target_class == "PortInputEntity"
                && c.property.as_deref() == Some("usageType")
        })
        .unwrap();
    assert_eq!(usage_type.value, Some(serde_json::json!([1, 2, 3])));

    // Operations are skipped: their names never become classes.
    for name in [
        "GetUasl",
        "CreateUaslReservation",
        "GetDronePortEnvironment",
    ] {
        assert!(ont.resolve_class(name).is_none(), "{name}");
    }
}

#[test]
fn port_discovery_aspect_model_loads_as_samm() {
    let ont = load_ontology_from_path(fixture("PortDiscoveryService_AspectModel.ttl")).unwrap();
    assert_eq!(ont.source.format.as_deref(), Some("samm"));
    assert_eq!(ont.classes.len(), 11, "{:?}", ont.class_names());
    assert_eq!(ont.relationships.len(), 5, "{:?}", ont.relationship_names());

    // The aspect (with an empty samm:properties) and its entities.
    for name in [
        "PortDiscoveryService",
        "Criteria",
        "GeoPoint",
        "FoundResource",
        "LocationIndexIdentifier",
    ] {
        assert!(ont.resolve_class(name).is_some(), "{name}");
    }

    // Single-source entity properties keep the plain property name.
    let location = ont.resolve_relationship("location").unwrap();
    assert_eq!(location.from_class.as_deref(), Some("Criteria"));
    assert_eq!(location.to_class.as_deref(), Some("GeoPoint"));
    for name in ["resource", "domainApp"] {
        let rel = ont.resolve_relationship(name).unwrap();
        assert_eq!(rel.from_class.as_deref(), Some("FoundResource"), "{name}");
    }

    // Shared property: one deterministic edge per source class.
    for class in ["RegisterResource", "UpdateResource"] {
        let rel = ont
            .resolve_relationship(&format!("locationIndexIdentifier_{class}"))
            .unwrap();
        assert_eq!(rel.from_class.as_deref(), Some(class));
        assert_eq!(rel.to_class.as_deref(), Some("LocationIndexIdentifier"));
    }
    assert!(ont
        .resolve_relationship("locationIndexIdentifier")
        .is_none());

    // Operations are skipped, including their input/output properties.
    for name in ["findResourceOperation", "registerResourceOperation"] {
        assert!(ont.resolve_class(name).is_none(), "{name}");
    }
    assert!(!ont
        .relationships
        .iter()
        .any(|r| r.name == "criteria" || r.name == "foundResources"));
}

/// Content detection decides, not the path: bytes with the SAMM meta-model
/// namespace load as `samm` even without a `.ttl` path hint.
#[test]
fn samm_detection_is_content_based() {
    let ttl = std::fs::read(fixture("UASL_AspectModel.ttl")).unwrap();
    let ont = load_ontology(&ttl, None).unwrap();
    assert_eq!(ont.source.format.as_deref(), Some("samm"));
    assert!(!ont.classes.is_empty());

    let ont = load_ontology(&ttl, Some("model.bin")).unwrap();
    assert_eq!(ont.source.format.as_deref(), Some("samm"));
}

/// A property shared by several entities is disambiguated per source class
/// and the bare shared name does not exist (its own test, separate from the
/// unknown-vocabulary rejections).
#[test]
fn shared_property_relationship_names_are_disambiguated() {
    let ont = load_ontology_from_path(fixture("UASL_AspectModel.ttl")).unwrap();
    let price_infos = ont
        .resolve_relationship("priceInfos_AircraftDetailEntity")
        .unwrap();
    assert_eq!(
        price_infos.from_class.as_deref(),
        Some("AircraftDetailEntity")
    );
    assert_eq!(price_infos.to_class.as_deref(), Some("PriceInfoEntity"));
    assert!(
        ont.relationships
            .iter()
            .any(|r| r.name == "priceInfos_DronePortDetailEntity"),
        "every source class keeps its own edge"
    );
    assert!(ont.resolve_relationship("priceInfos").is_none());
}

/// Round trip through the same library path as `otg build` and the MCP
/// server (`load_ontology_from_path` + `Engine::build`): a valid Intent JSON
/// over fixture vocabulary compiles to parameter-bound Cypher with no
/// literal value in the query text.
#[test]
fn uasl_intent_round_trips_to_parameter_bound_cypher() {
    let engine = uasl_engine();
    let intent: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(fixture("uasl_intent.json")).unwrap())
            .unwrap();
    let emitted = engine.build_from_json(&intent, Dialect::Cypher25).unwrap();

    assert_eq!(
        emitted.query,
        "CYPHER 25\n\
         MATCH (uasl:UaslEntity)-[:uaslPoints]->(point:UaslPointEntity)\n\
         FILTER uasl.uaslId = $param_0\n\
         RETURN point.uaslPointId AS point_id\n\
         LIMIT 20"
    );
    assert_eq!(
        emitted.params.get("param_0"),
        Some(&serde_json::json!("UASL-001"))
    );
    assert!(!emitted.query.contains("UASL-001"), "{}", emitted.query);
}

/// The disambiguated name of a shared entity property validates and compiles
/// like any other relationship.
#[test]
fn shared_suffixed_relationship_round_trips() {
    let engine = uasl_engine();
    let intent = serde_json::json!({
        "start": { "class": "AircraftDetailEntity", "alias": "aircraft" },
        "traverse": [
            { "relationship": "priceInfos_AircraftDetailEntity", "direction": "out",
              "to": { "class": "PriceInfoEntity", "alias": "price" } }
        ],
        "filter": [
            { "alias": "aircraft", "property": "aircraftInfoId", "op": "eq", "value": "AC-42" }
        ],
        "return": [
            { "alias": "price", "property": "priceId", "as_name": "price_id" }
        ]
    });
    let emitted = engine.build_from_json(&intent, Dialect::Cypher25).unwrap();
    assert_eq!(
        emitted.query,
        "CYPHER 25\n\
         MATCH (aircraft:AircraftDetailEntity)-[:priceInfos_AircraftDetailEntity]->(price:PriceInfoEntity)\n\
         FILTER aircraft.aircraftInfoId = $param_0\n\
         RETURN price.priceId AS price_id"
    );
    assert_eq!(
        emitted.params.get("param_0"),
        Some(&serde_json::json!("AC-42"))
    );
}

#[test]
fn intent_with_unknown_class_is_rejected() {
    let engine = uasl_engine();
    // Control: the same engine compiles a valid Intent over the loaded
    // fixture, so this test fails when SAMM loading is broken instead of
    // passing vacuously on an empty ontology.
    let valid = serde_json::json!({
        "start": { "class": "UaslEntity", "alias": "uasl" },
        "return": [{ "alias": "uasl", "aggregate": "count" }]
    });
    engine
        .build_from_json(&valid, Dialect::Cypher25)
        .expect("a valid Intent over the fixture must compile");
    let intent = serde_json::json!({
        "start": { "class": "NotInModel", "alias": "x" },
        "return": [{ "alias": "x", "aggregate": "count" }]
    });
    let msg = engine
        .build_from_json(&intent, Dialect::Cypher25)
        .unwrap_err()
        .to_string();
    assert!(msg.contains("unknown class: NotInModel"), "{msg}");
}

#[test]
fn intent_with_unknown_property_is_rejected() {
    let engine = uasl_engine();
    let intent = serde_json::json!({
        "start": { "class": "UaslEntity", "alias": "uasl" },
        "filter": [
            { "alias": "uasl", "property": "uaslIdX", "op": "eq", "value": "1" }
        ],
        "return": [{ "alias": "uasl" }]
    });
    let msg = engine
        .build_from_json(&intent, Dialect::Cypher25)
        .unwrap_err()
        .to_string();
    assert!(
        msg.contains("unknown property 'uaslIdX' on class 'UaslEntity'"),
        "{msg}"
    );
}

#[test]
fn intent_with_unknown_relationship_is_rejected() {
    let engine = uasl_engine();
    // `noSuchRelationship` is genuinely undeclared vocabulary; the source
    // and target classes are valid fixture classes, so the rejection can
    // only come from the relationship term itself.
    let intent = serde_json::json!({
        "start": { "class": "UaslEntity", "alias": "uasl" },
        "traverse": [
            { "relationship": "noSuchRelationship", "direction": "out",
              "to": { "class": "PriceInfoEntity", "alias": "price" } }
        ],
        "return": [{ "alias": "price" }]
    });
    let msg = engine
        .build_from_json(&intent, Dialect::Cypher25)
        .unwrap_err()
        .to_string();
    assert!(
        msg.contains("unknown relationship: noSuchRelationship"),
        "{msg}"
    );
}

// --- Regression: the other Turtle formats keep their own adapters.

#[test]
fn plain_owl_ttl_is_not_claimed_by_samm() {
    let ttl = include_str!("../../../examples/manufacturing.owl.ttl");
    // No SAMM meta-model namespace: this adapter declines by content, even
    // with a `.ttl` path hint.
    assert!(!SammAdapter::detect(
        ttl.as_bytes(),
        Some("manufacturing.owl.ttl")
    ));
    let ont = load_ontology(ttl.as_bytes(), Some("manufacturing.owl.ttl")).unwrap();
    assert_eq!(ont.source.format.as_deref(), Some("turtle_owl"));
    assert!(ont.classes.iter().any(|c| c.name == "Product"));
}

#[test]
fn shacl_and_skos_ttl_keep_their_adapters() {
    let shacl = "\
@prefix ex: <http://example.org/ontographia/check#> .
@prefix owl: <http://www.w3.org/2002/07/owl#> .
@prefix sh: <http://www.w3.org/ns/shacl#> .
ex:Person a owl:Class .
_:shape a sh:NodeShape ; sh:targetClass ex:Person .
";
    assert!(!SammAdapter::detect(
        shacl.as_bytes(),
        Some("shape.shacl.ttl")
    ));
    let ont = load_ontology(shacl.as_bytes(), Some("shape.shacl.ttl")).unwrap();
    assert_eq!(ont.source.format.as_deref(), Some("shacl"));

    let skos = "\
@prefix ex: <http://example.org/ontographia/check#> .
@prefix skos: <http://www.w3.org/2004/02/skos/core#> .
ex:ConceptA a skos:Concept ; skos:broader ex:ConceptB .
ex:ConceptB a skos:Concept .
";
    assert!(!SammAdapter::detect(
        skos.as_bytes(),
        Some("vocab.skos.ttl")
    ));
    let ont = load_ontology(skos.as_bytes(), Some("vocab.skos.ttl")).unwrap();
    assert_eq!(ont.source.format.as_deref(), Some("skos"));
}
