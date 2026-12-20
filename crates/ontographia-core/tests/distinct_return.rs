use indexmap::IndexMap;
use ontographia_core::com::{
    CanonicalOntology, ClassDef, Datatype, PropertyDef, RelDef, RelDirection,
};
use ontographia_core::emit::Dialect;
use ontographia_core::engine::Engine;
use ontographia_core::intent::Intent;

fn bom_ontology() -> CanonicalOntology {
    CanonicalOntology {
        classes: vec![
            ClassDef {
                name: "Part".into(),
                iri: None,
                super_classes: vec![],
                description: None,
                irdi: None,
                exact_mappings: vec![],
            },
            ClassDef {
                name: "Usage".into(),
                iri: None,
                super_classes: vec![],
                description: None,
                irdi: None,
                exact_mappings: vec![],
            },
            ClassDef {
                name: "Chapter".into(),
                iri: None,
                super_classes: vec![],
                description: None,
                irdi: None,
                exact_mappings: vec![],
            },
        ],
        relationships: vec![
            RelDef {
                name: "USES_ITEM".into(),
                from_class: Some("Usage".into()),
                to_class: Some("Part".into()),
                direction: RelDirection::Out,
                iri: None,
                properties: vec![],
            },
            RelDef {
                name: "IN_CHAPTER".into(),
                from_class: Some("Usage".into()),
                to_class: Some("Chapter".into()),
                direction: RelDirection::Out,
                iri: None,
                properties: vec![],
            },
        ],
        properties: vec![
            PropertyDef {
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
            },
            PropertyDef {
                name: "name".into(),
                iri: None,
                owner_class: "Chapter".into(),
                datatype: Datatype::String,
                required: false,
                unique: false,
                identifier: false,
                unit: None,
                irdi: None,
                exact_mappings: vec![],
            },
        ],
        constraints: vec![],
        namespaces: IndexMap::new(),
        source: Default::default(),
    }
}

fn many_to_one_intent_json(distinct: Option<bool>) -> serde_json::Value {
    let mut obj = serde_json::json!({
        "start": {"class": "Part", "alias": "part"},
        "traverse": [
            {
                "relationship": "USES_ITEM",
                "direction": "in",
                "to": {"class": "Usage", "alias": "u"}
            },
            {
                "relationship": "IN_CHAPTER",
                "direction": "out",
                "to": {"class": "Chapter", "alias": "ch"}
            }
        ],
        "filter": [
            {"alias": "part", "property": "name", "op": "eq", "value": "M5 x 10mm Screw"}
        ],
        "return": [
            {"alias": "ch", "property": "name", "as_name": "chapter"}
        ],
        "order_by": {"alias": "ch", "property": "name", "descending": false},
        "skip": 1,
        "limit": 10
    });
    if let Some(d) = distinct {
        obj.as_object_mut()
            .unwrap()
            .insert("distinct".into(), serde_json::json!(d));
    }
    obj
}

#[test]
fn distinct_true_emits_return_distinct_in_cypher25_and_cypher5() {
    let engine = Engine::new(bom_ontology());
    let intent: Intent = serde_json::from_value(many_to_one_intent_json(Some(true))).unwrap();

    let c25 = engine.build(intent.clone(), Dialect::Cypher25).unwrap();
    assert_eq!(
        c25.query,
        "CYPHER 25\n\
         MATCH (part:Part)<-[:USES_ITEM]-(u:Usage)-[:IN_CHAPTER]->(ch:Chapter)\n\
         FILTER part.name = $param_0\n\
         RETURN DISTINCT ch.name AS chapter\n\
         ORDER BY ch.name ASC\n\
         SKIP 1\n\
         LIMIT 10"
    );
    assert_eq!(
        c25.params.get("param_0"),
        Some(&serde_json::json!("M5 x 10mm Screw"))
    );

    let c5 = engine.build(intent, Dialect::Cypher5).unwrap();
    assert_eq!(
        c5.query,
        "CYPHER 5\n\
         MATCH (part:Part)<-[:USES_ITEM]-(u:Usage)-[:IN_CHAPTER]->(ch:Chapter)\n\
         WHERE part.name = $param_0\n\
         RETURN DISTINCT ch.name AS chapter\n\
         ORDER BY ch.name ASC\n\
         SKIP 1\n\
         LIMIT 10"
    );
    assert_eq!(c5.params, c25.params);
}

#[test]
fn distinct_false_and_omitted_produce_identical_non_distinct_output() {
    let engine = Engine::new(bom_ontology());
    let omitted: Intent = serde_json::from_value(many_to_one_intent_json(None)).unwrap();
    let explicit_false: Intent =
        serde_json::from_value(many_to_one_intent_json(Some(false))).unwrap();

    assert!(!omitted.distinct);
    assert_eq!(omitted, explicit_false);

    for dialect in [Dialect::Cypher25, Dialect::Cypher5] {
        let out_omitted = engine.build(omitted.clone(), dialect).unwrap();
        let out_false = engine.build(explicit_false.clone(), dialect).unwrap();
        assert_eq!(out_omitted.query, out_false.query);
        assert_eq!(out_omitted.params, out_false.params);
        assert!(out_omitted.query.contains("\nRETURN ch.name AS chapter\n"));
        assert!(!out_omitted.query.contains("RETURN DISTINCT"));
    }
}

#[test]
fn distinct_only_changes_return_keyword() {
    let engine = Engine::new(bom_ontology());
    let without: Intent = serde_json::from_value(many_to_one_intent_json(Some(false))).unwrap();
    let with_distinct: Intent =
        serde_json::from_value(many_to_one_intent_json(Some(true))).unwrap();

    for dialect in [Dialect::Cypher25, Dialect::Cypher5] {
        let a = engine.build(without.clone(), dialect).unwrap();
        let b = engine.build(with_distinct.clone(), dialect).unwrap();
        assert_eq!(a.params, b.params);
        assert_eq!(a.query.replace("\nRETURN ", "\nRETURN DISTINCT "), b.query);
    }
}

#[test]
fn intent_json_schema_includes_distinct_and_unknown_fields_are_rejected() {
    let engine = Engine::new(bom_ontology());
    let schema = engine.intent_json_schema();
    let distinct_prop = &schema["properties"]["distinct"];
    assert_eq!(distinct_prop["type"], serde_json::json!("boolean"));
    let required = schema["required"].as_array().expect("required array");
    assert!(!required.contains(&serde_json::json!("distinct")));

    let mut invalid = many_to_one_intent_json(Some(true));
    invalid
        .as_object_mut()
        .unwrap()
        .insert("distinct_on".into(), serde_json::json!(["ch"]));
    let err = serde_json::from_value::<Intent>(invalid)
        .unwrap_err()
        .to_string();
    assert!(err.contains("unknown field `distinct_on`"), "{err}");
}
