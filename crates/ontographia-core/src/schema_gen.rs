use crate::com::CanonicalOntology;

pub fn intent_json_schema(ontology: &CanonicalOntology) -> serde_json::Value {
    let mut schema = serde_json::to_value(schemars::schema_for!(crate::intent::Intent))
        .expect("schema serialization");
    enrich_with_ontology(&mut schema, ontology);
    schema
}

fn enrich_with_ontology(schema: &mut serde_json::Value, ontology: &CanonicalOntology) {
    let classes: Vec<serde_json::Value> = ontology
        .classes
        .iter()
        .map(|c| serde_json::json!(c.name))
        .collect();
    let relationships: Vec<serde_json::Value> = ontology
        .relationships
        .iter()
        .map(|r| serde_json::json!(r.name))
        .collect();

    // schemars 1.x emits $ref-based defs; inject enums there (not only top-level properties).
    if let Some(defs) = schema.get_mut("$defs") {
        if let Some(node_ref) = defs.get_mut("NodeRef") {
            inject_enum_on_field(node_ref, "class", &classes);
        }
        if let Some(step) = defs.get_mut("TraverseStep") {
            if let Some(props) = step.get_mut("properties").and_then(|p| p.as_object_mut()) {
                if let Some(rel) = props.get_mut("relationship") {
                    if let Some(obj) = rel.as_object_mut() {
                        obj.insert(
                            "enum".into(),
                            serde_json::Value::Array(relationships.clone()),
                        );
                    }
                }
            }
        }
    }

    // schemars 0.8 inline layout (legacy)
    if let Some(props) = schema.get_mut("properties") {
        if let Some(start) = props.get_mut("start") {
            inject_enum_on_field(start, "class", &classes);
        }
        if let Some(traverse) = props.get_mut("traverse") {
            if let Some(items) = traverse
                .get_mut("items")
                .and_then(|i| i.get_mut("properties"))
            {
                if let Some(rel) = items.get_mut("relationship") {
                    rel.as_object_mut().map(|o| {
                        o.insert(
                            "enum".into(),
                            serde_json::Value::Array(relationships.clone()),
                        )
                    });
                }
                if let Some(to) = items.get_mut("to") {
                    inject_enum_on_field(to, "class", &classes);
                }
            }
        }
    }
}

fn inject_enum_on_field(parent: &mut serde_json::Value, field: &str, values: &[serde_json::Value]) {
    if let Some(props) = parent.get_mut("properties").and_then(|p| p.as_object_mut()) {
        if let Some(target) = props.get_mut(field) {
            if let Some(obj) = target.as_object_mut() {
                obj.insert("enum".into(), serde_json::Value::Array(values.to_vec()));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::com::{CanonicalOntology, ClassDef, RelDef, RelDirection};

    fn sample_ontology() -> CanonicalOntology {
        CanonicalOntology {
            classes: vec![
                ClassDef {
                    name: "Line".into(),
                    iri: None,
                    super_classes: vec![],
                    description: None,
                    irdi: None,
                    exact_mappings: vec![],
                },
                ClassDef {
                    name: "Plant".into(),
                    iri: None,
                    super_classes: vec![],
                    description: None,
                    irdi: None,
                    exact_mappings: vec![],
                },
            ],
            relationships: vec![RelDef {
                name: "located_at".into(),
                from_class: Some("Line".into()),
                to_class: Some("Plant".into()),
                direction: RelDirection::Out,
                iri: None,
                properties: vec![],
            }],
            properties: vec![],
            constraints: vec![],
            namespaces: indexmap::IndexMap::new(),
            source: Default::default(),
        }
    }

    #[test]
    fn schema_includes_class_enums_in_defs() {
        let schema = intent_json_schema(&sample_ontology());
        let class_enum = schema["$defs"]["NodeRef"]["properties"]["class"]["enum"]
            .as_array()
            .expect("class enum");
        assert!(class_enum.contains(&serde_json::json!("Line")));
        assert!(class_enum.contains(&serde_json::json!("Plant")));

        let rel_enum = schema["$defs"]["TraverseStep"]["properties"]["relationship"]["enum"]
            .as_array()
            .expect("relationship enum");
        assert!(rel_enum.contains(&serde_json::json!("located_at")));
    }

    #[test]
    fn schema_includes_not_exists() {
        let schema = intent_json_schema(&sample_ontology());
        assert!(
            schema["properties"]["not_exists"].is_object(),
            "not_exists property: {schema}"
        );
        assert!(
            schema["$defs"]["SubPattern"].is_object(),
            "SubPattern definition: {schema}"
        );
    }

    #[test]
    fn schema_disallows_additional_properties() {
        let schema = intent_json_schema(&sample_ontology());
        assert_eq!(
            schema["additionalProperties"],
            serde_json::json!(false),
            "Intent"
        );
        for def in [
            "NodeRef",
            "SubPattern",
            "TraverseStep",
            "FilterExpr",
            "ReturnItem",
            "OrderBy",
        ] {
            assert_eq!(
                schema["$defs"][def]["additionalProperties"],
                serde_json::json!(false),
                "{def}"
            );
        }
    }

    /// Issue #190: the relationship variable is part of the TraverseStep
    /// definition, so constrained decoding can emit it.
    #[test]
    fn schema_includes_traverse_alias() {
        let schema = intent_json_schema(&sample_ontology());
        let step = &schema["$defs"]["TraverseStep"];
        assert!(
            step["properties"]["alias"].is_object(),
            "TraverseStep.alias: {step}"
        );
        assert_eq!(step["additionalProperties"], serde_json::json!(false));
    }

    #[test]
    fn schema_includes_traverse_from() {
        let schema = intent_json_schema(&sample_ontology());
        let step = &schema["$defs"]["TraverseStep"];
        assert!(
            step["properties"]["from"].is_object(),
            "TraverseStep.from: {step}"
        );
        let description = step["properties"]["from"]["description"]
            .as_str()
            .unwrap_or_default();
        assert!(
            description.contains("already-bound") && description.contains("previous step"),
            "TraverseStep.from description states the branching rule: {description}"
        );
        assert_eq!(step["additionalProperties"], serde_json::json!(false));
    }
}
