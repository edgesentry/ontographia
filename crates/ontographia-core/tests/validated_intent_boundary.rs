//! The only public path from an `Intent` to emitted Cypher goes through
//! `validate_intent`. `ValidatedIntent` has private fields (see the
//! `compile_fail` doctests on the type), so these tests pin the remaining
//! behavior: validation rejects hostile input before any AST exists, and the
//! manual pipeline produces byte-identical output to `Engine::build`.

use indexmap::IndexMap;
use ontographia_core::builder::{build_ast, validate_intent};
use ontographia_core::com::{CanonicalOntology, ClassDef, Datatype, PropertyDef};
use ontographia_core::emit::{emit_query, Dialect};
use ontographia_core::engine::Engine;
use ontographia_core::intent::Intent;
use ontographia_core::OntographiaError;

fn part_ontology() -> CanonicalOntology {
    CanonicalOntology {
        classes: vec![ClassDef {
            name: "Part".into(),
            iri: None,
            super_classes: vec![],
            description: None,
            irdi: None,
            exact_mappings: vec![],
        }],
        relationships: vec![],
        properties: vec![PropertyDef {
            name: "name".into(),
            iri: None,
            owner_class: "Part".into(),
            datatype: Datatype::String,
            required: false,
            unique: false,
            identifier: false,
            unit: None,
            irdi: None,
            exact_mappings: vec![],
        }],
        constraints: vec![],
        namespaces: IndexMap::new(),
        source: Default::default(),
    }
}

fn intent(alias: &str) -> Intent {
    serde_json::from_value(serde_json::json!({
        "start": {"class": "Part", "alias": alias},
        "filter": [{"alias": alias, "property": "name", "op": "eq", "value": "bracket"}],
        "return": [{"alias": alias, "property": "name"}]
    }))
    .expect("intent JSON")
}

#[test]
fn hostile_alias_never_becomes_a_validated_intent() {
    let ontology = part_ontology();
    let hostile = "r) DETACH DELETE r //";

    let err = validate_intent(&ontology, intent(hostile)).expect_err("must reject");
    assert!(matches!(err, OntographiaError::Validation(_)), "{err:?}");
    assert!(
        err.to_string().contains("invalid Cypher identifier"),
        "{err}"
    );

    let engine_err = Engine::new(ontology)
        .build(intent(hostile), Dialect::Cypher25)
        .expect_err("engine must reject");
    assert_eq!(engine_err.to_string(), err.to_string());
}

#[test]
fn manual_pipeline_matches_engine_build() {
    let ontology = part_ontology();
    let engine = Engine::new(ontology.clone());

    for dialect in [Dialect::Cypher25, Dialect::Cypher5, Dialect::Gql] {
        let validated = validate_intent(&ontology, intent("p")).expect("valid intent");
        assert_eq!(
            format!("{:?}", validated.intent()),
            format!("{:?}", intent("p"))
        );
        assert_eq!(
            validated.params().get("param_0"),
            Some(&serde_json::json!("bracket"))
        );
        assert_eq!(validated.params().len(), 1);

        let ast = build_ast(&ontology, &validated).expect("ast");
        let manual = emit_query(dialect, &ast, validated.params()).expect("emit");
        let built = engine.build(intent("p"), dialect).expect("engine build");
        assert_eq!(manual.query, built.query);
        assert_eq!(manual.params, built.params);
        assert!(!manual.query.contains("DETACH"), "{}", manual.query);
        assert!(manual.query.contains("RETURN p.name"), "{}", manual.query);

        let from_json = engine
            .build_from_json(&serde_json::to_value(intent("p")).expect("intent"), dialect)
            .expect("engine build_from_json");
        assert_eq!(from_json.query, built.query);
        assert_eq!(from_json.params, built.params);
    }
}
