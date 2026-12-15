use super::{ontology, so101_on_label, FakeLookup};
use crate::value_linking::link_values;
use crate::Engine;

#[test]
fn same_input_twice_gives_identical_output() {
    let lookup = FakeLookup::default().with_count("Robot", "id", 1);
    let first = link_values(&ontology(), so101_on_label(), &lookup).unwrap();
    let second = link_values(&ontology(), so101_on_label(), &lookup).unwrap();
    assert_eq!(first, second);
    assert_eq!(
        serde_json::to_string(&first).unwrap(),
        serde_json::to_string(&second).unwrap()
    );
}

#[test]
fn lookup_query_is_parameter_bound_and_never_interpolates_literal() {
    let lookup = FakeLookup::default().with_count("Robot", "id", 1);
    let _ = link_values(&ontology(), so101_on_label(), &lookup).unwrap();
    let queries = lookup.queries.borrow();
    assert!(!queries.is_empty());
    for query in queries.iter() {
        assert!(query.cypher.contains("$value"));
        assert!(!query.cypher.contains("SO-101"));
        assert_eq!(
            query.params.get("value"),
            Some(&serde_json::Value::String("SO-101".into()))
        );
    }
    assert!(queries.iter().any(|query| {
        query.cypher == "MATCH (n:`Robot`) WHERE n.`id` = $value RETURN count(n) AS c"
    }));
}

#[test]
fn engine_build_output_is_unchanged_by_value_linking_module() {
    let engine = Engine::new(ontology());
    let before = engine
        .build(so101_on_label(), crate::emit::Dialect::Cypher25)
        .unwrap();
    let lookup = FakeLookup::default().with_count("Robot", "id", 1);
    let linked = engine.link_values(so101_on_label(), &lookup).unwrap();
    assert_eq!(linked.intent.filter[0].property, "id");
    let after = engine
        .build(so101_on_label(), crate::emit::Dialect::Cypher25)
        .unwrap();
    assert_eq!(before.query, after.query);
    assert_eq!(before.params, after.params);
    assert!(after.query.contains("r.label = $param_0"));
}
