use ontographia_core::com::{
    CanonicalOntology, ClassDef, Datatype, PropertyDef, RelDef, RelDirection,
};
use ontographia_core::intent::{Direction, Intent, NodeRef, ReturnItem, SubPattern, TraverseStep};
use ontographia_core::{Dialect, Engine};

fn branching_ontology() -> CanonicalOntology {
    let class = |name: &str| ClassDef {
        name: name.into(),
        iri: None,
        super_classes: vec![],
        description: None,
        irdi: None,
        exact_mappings: vec![],
    };
    let rel = |name: &str, to: &str| RelDef {
        name: name.into(),
        iri: None,
        from_class: Some("QuantityDifference".into()),
        to_class: Some(to.into()),
        direction: RelDirection::Out,
        properties: vec![],
    };
    let prop = |name: &str, owner: &str| PropertyDef {
        name: name.into(),
        iri: None,
        owner_class: owner.into(),
        datatype: Datatype::String,
        required: false,
        unique: false,
        identifier: false,
        unit: None,
        irdi: None,
        exact_mappings: vec![],
    };

    CanonicalOntology {
        classes: vec![
            class("QuantityDifference"),
            class("Part"),
            class("Container"),
            class("Version"),
        ],
        relationships: vec![
            rel("COMPARES_PART", "Part"),
            rel("COMPARED_IN", "Container"),
            rel("FOR_VARIANT", "Version"),
        ],
        properties: vec![
            prop("id", "QuantityDifference"),
            prop("part_number", "Part"),
            prop("container_code", "Container"),
            prop("version_code", "Version"),
        ],
        constraints: vec![],
        namespaces: Default::default(),
        source: Default::default(),
    }
}

fn node(class: &str, alias: &str) -> NodeRef {
    NodeRef {
        class: class.into(),
        alias: alias.into(),
    }
}

fn step(relationship: &str, direction: Direction, from: Option<&str>, to: NodeRef) -> TraverseStep {
    TraverseStep {
        relationship: relationship.into(),
        direction,
        from: from.map(str::to_string),
        to,
        alias: None,
        min_hops: None,
        max_hops: None,
    }
}

fn property_return(alias: &str, property: &str, as_name: &str) -> ReturnItem {
    ReturnItem {
        alias: alias.into(),
        property: Some(property.into()),
        aggregate: None,
        as_name: Some(as_name.into()),
    }
}

fn count_return(alias: &str) -> ReturnItem {
    ReturnItem {
        alias: alias.into(),
        property: None,
        aggregate: Some(ontographia_core::intent::AggregateFn::Count),
        as_name: None,
    }
}

fn intent(traverse: Vec<TraverseStep>, returns: Vec<ReturnItem>) -> Intent {
    Intent {
        start: node("QuantityDifference", "d"),
        traverse,
        filter: vec![],
        not_exists: vec![],
        r#return: returns,
        order_by: None,
        limit: None,
        skip: None,
        optional: false,
        distinct: false,
    }
}

fn sibling_intent() -> Intent {
    intent(
        vec![
            step("COMPARES_PART", Direction::Out, None, node("Part", "part")),
            step(
                "COMPARED_IN",
                Direction::Out,
                Some("d"),
                node("Container", "container"),
            ),
            step(
                "FOR_VARIANT",
                Direction::Out,
                Some("d"),
                node("Version", "version"),
            ),
        ],
        vec![
            property_return("part", "part_number", "part_number"),
            property_return("container", "container_code", "container_code"),
            property_return("version", "version_code", "version_code"),
        ],
    )
}

fn engine() -> Engine {
    Engine::new(branching_ontology())
}

#[test]
fn sibling_edges_from_bound_alias_compile_and_project_each_target() {
    let emitted = engine()
        .build(sibling_intent(), Dialect::Cypher25)
        .expect("sibling edges from a bound alias should compile");

    assert_eq!(
        emitted.query,
        "CYPHER 25\n\
         MATCH (d:QuantityDifference)-[:COMPARES_PART]->(part:Part), (d)-[:COMPARED_IN]->(container:Container), (d)-[:FOR_VARIANT]->(version:Version)\n\
         RETURN part.part_number AS part_number, container.container_code AS container_code, version.version_code AS version_code"
    );
}

#[test]
fn branching_compiles_for_cypher5_and_optional_match() {
    let cypher5 = engine()
        .build(sibling_intent(), Dialect::Cypher5)
        .expect("branching should compile for Cypher 5");
    assert!(
        cypher5.query.starts_with(
            "CYPHER 5\nMATCH (d:QuantityDifference)-[:COMPARES_PART]->(part:Part), (d)-[:COMPARED_IN]->(container:Container), (d)-[:FOR_VARIANT]->(version:Version)"
        ),
        "{}",
        cypher5.query
    );

    let mut optional = sibling_intent();
    optional.optional = true;
    let emitted = engine()
        .build(optional, Dialect::Cypher25)
        .expect("optional branching should compile");
    assert!(
        emitted.query.starts_with(
            "CYPHER 25\nOPTIONAL MATCH (d:QuantityDifference)-[:COMPARES_PART]->(part:Part), (d)-[:COMPARED_IN]->(container:Container), (d)-[:FOR_VARIANT]->(version:Version)"
        ),
        "{}",
        emitted.query
    );
}

#[test]
fn linear_intent_without_from_compiles_unchanged() {
    let linear_steps = |use_redundant_from: bool| {
        vec![
            step(
                "COMPARES_PART",
                Direction::Out,
                use_redundant_from.then_some("d"),
                node("Part", "part"),
            ),
            step(
                "COMPARES_PART",
                Direction::In,
                use_redundant_from.then_some("part"),
                node("QuantityDifference", "other"),
            ),
        ]
    };
    let returns = || vec![property_return("other", "id", "other_id")];
    let expected = "CYPHER 25\n\
         MATCH (d:QuantityDifference)-[:COMPARES_PART]->(part:Part)<-[:COMPARES_PART]-(other:QuantityDifference)\n\
         RETURN other.id AS other_id";

    let without_from = engine()
        .build(intent(linear_steps(false), returns()), Dialect::Cypher25)
        .expect("linear intent without from should compile");
    assert_eq!(without_from.query, expected);

    let with_redundant_from = engine()
        .build(intent(linear_steps(true), returns()), Dialect::Cypher25)
        .expect("redundant linear from aliases should compile");
    assert_eq!(with_redundant_from.query, expected);
}

#[test]
fn from_unbound_alias_is_rejected() {
    let mut never_bound = intent(
        vec![step(
            "COMPARES_PART",
            Direction::Out,
            Some("missing"),
            node("Part", "part"),
        )],
        vec![count_return("part")],
    );
    let err = engine()
        .build(never_bound.clone(), Dialect::Cypher25)
        .expect_err("an unbound from alias must be rejected");
    assert_eq!(
        err.to_string(),
        "validation error: traverse[0].from 'missing' is not a bound node alias; it must name start.alias or an earlier traverse[].to.alias"
    );

    never_bound.traverse.push(step(
        "COMPARES_PART",
        Direction::In,
        None,
        node("QuantityDifference", "later"),
    ));
    never_bound.traverse[0].from = Some("later".into());
    let err = engine()
        .build(never_bound, Dialect::Cypher25)
        .expect_err("a from alias bound only by a later step must be rejected");
    assert_eq!(
        err.to_string(),
        "validation error: traverse[0].from 'later' is not a bound node alias; it must name start.alias or an earlier traverse[].to.alias"
    );
}

#[test]
fn from_relationship_alias_is_rejected() {
    let mut branching = intent(
        vec![
            step("COMPARES_PART", Direction::Out, None, node("Part", "part")),
            step(
                "COMPARED_IN",
                Direction::Out,
                Some("link"),
                node("Container", "container"),
            ),
        ],
        vec![count_return("container")],
    );
    branching.traverse[0].alias = Some("link".into());

    let err = engine()
        .build(branching, Dialect::Cypher25)
        .expect_err("a relationship alias is not a node alias and cannot be used as from");
    assert!(
        err.to_string().contains(
            "traverse[1].from 'link' is not a bound node alias; it must name start.alias or an earlier traverse[].to.alias"
        ),
        "{err}"
    );
}

#[test]
fn relationship_not_originating_from_from_class_is_rejected() {
    let invalid = intent(
        vec![
            step("COMPARES_PART", Direction::Out, None, node("Part", "part")),
            step(
                "COMPARES_PART",
                Direction::In,
                None,
                node("QuantityDifference", "other"),
            ),
            step(
                "COMPARED_IN",
                Direction::Out,
                Some("part"),
                node("Container", "container"),
            ),
        ],
        vec![count_return("container")],
    );

    let err = engine()
        .build(invalid, Dialect::Cypher25)
        .expect_err("the step must be validated against the class of its from alias");
    assert!(
        err.to_string().contains(
            "relationship 'COMPARED_IN' cannot start from class 'Part' with direction 'out'"
        ),
        "{err}"
    );
}

#[test]
fn duplicate_alias_still_rejected_with_branching() {
    let duplicate = intent(
        vec![
            step("COMPARES_PART", Direction::Out, None, node("Part", "part")),
            step(
                "COMPARED_IN",
                Direction::Out,
                Some("d"),
                node("Container", "part"),
            ),
        ],
        vec![count_return("part")],
    );

    let err = engine()
        .build(duplicate, Dialect::Cypher25)
        .expect_err("duplicate aliases must still be rejected");
    assert_eq!(err.to_string(), "validation error: duplicate alias: part");
}

#[test]
fn from_inside_not_exists_is_rejected() {
    let mut invalid = intent(vec![], vec![count_return("d")]);
    invalid.not_exists = vec![SubPattern {
        start: node("Container", "container"),
        traverse: vec![step(
            "COMPARED_IN",
            Direction::In,
            Some("container"),
            node("QuantityDifference", "d"),
        )],
        filter: vec![],
    }];

    let err = engine()
        .build(invalid, Dialect::Cypher25)
        .expect_err("from inside not_exists must be rejected");
    assert_eq!(
        err.to_string(),
        "validation error: not_exists[0]: traverse.from is not supported inside not_exists"
    );
}

#[test]
fn inbound_branch_uses_from_class() {
    let inbound_branch = intent(
        vec![
            step("COMPARES_PART", Direction::Out, None, node("Part", "part")),
            step(
                "COMPARED_IN",
                Direction::Out,
                Some("d"),
                node("Container", "container"),
            ),
            step(
                "COMPARES_PART",
                Direction::In,
                Some("part"),
                node("QuantityDifference", "other"),
            ),
        ],
        vec![property_return("other", "id", "other_id")],
    );

    let emitted = engine()
        .build(inbound_branch, Dialect::Cypher25)
        .expect("an inbound branch must validate against the from alias's class");
    assert_eq!(
        emitted.query,
        "CYPHER 25\n\
         MATCH (d:QuantityDifference)-[:COMPARES_PART]->(part:Part), (d)-[:COMPARED_IN]->(container:Container), (part)<-[:COMPARES_PART]-(other:QuantityDifference)\n\
         RETURN other.id AS other_id"
    );
}

#[test]
fn intent_json_with_from_round_trips_through_serde() {
    let json = serde_json::json!({
        "start": {"class": "QuantityDifference", "alias": "d"},
        "traverse": [{
            "relationship": "COMPARES_PART",
            "direction": "out",
            "from": "d",
            "to": {"class": "Part", "alias": "part"}
        }],
        "return": [{"alias": "part", "property": "part_number", "as_name": "part_number"}]
    });

    let intent: Intent = serde_json::from_value(json).expect("from must be a known field");
    assert_eq!(intent.traverse[0].from.as_deref(), Some("d"));

    let serialized = serde_json::to_value(&intent).expect("intent serializes");
    assert_eq!(serialized["traverse"][0]["from"], serde_json::json!("d"));
    let reparsed: Intent = serde_json::from_value(serialized).expect("round-trip parses");
    assert_eq!(reparsed, intent);

    let emitted = engine()
        .build(intent, Dialect::Cypher25)
        .expect("deserialized branching intent compiles");
    assert!(
        emitted
            .query
            .contains("MATCH (d:QuantityDifference)-[:COMPARES_PART]->(part:Part)"),
        "{}",
        emitted.query
    );
}
