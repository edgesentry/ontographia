use indexmap::IndexMap;
use ontographia_core::com::{
    CanonicalOntology, ClassDef, Datatype, PropertyDef, RelDef, RelDirection, RelPropertyDef,
    SourceMetadata,
};
use ontographia_core::error::{OntographiaError, Result};
use serde::de::value::MapAccessDeserializer;
use serde::de::{Error, IgnoredAny, MapAccess, Visitor};
use serde::Deserialize;

use crate::registry::OntologyAdapter;

#[derive(Debug, Deserialize)]
#[allow(dead_code)]
struct LinkMlSchema {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    prefixes: IndexMap<String, String>,
    #[serde(default)]
    default_range: Option<String>,
    classes: UniqueClasses,
    #[serde(default)]
    slots: IndexMap<String, LinkMlSlot>,
}

#[derive(Debug, Deserialize)]
struct LinkMlClass {
    #[serde(default)]
    is_a: Option<String>,
    #[serde(default)]
    slots: Vec<String>,
    #[serde(default)]
    slot_usage: IndexMap<String, LinkMlSlot>,
    #[serde(default)]
    description: Option<String>,
}

/// LinkML `classes` mapping that rejects duplicate keys. A YAML mapping with
/// a repeated class name would otherwise keep only the last declaration, so
/// the earlier definition would silently disappear before the structural
/// check could report the clash (issue #188).
#[derive(Debug, Default)]
struct UniqueClasses(IndexMap<String, LinkMlClass>);

impl<'de> Deserialize<'de> for UniqueClasses {
    fn deserialize<D>(deserializer: D) -> std::result::Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct ClassesVisitor;

        impl<'de> Visitor<'de> for ClassesVisitor {
            type Value = UniqueClasses;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("a mapping of class names to class definitions")
            }

            fn visit_map<A>(self, mut map: A) -> std::result::Result<Self::Value, A::Error>
            where
                A: MapAccess<'de>,
            {
                let mut classes: IndexMap<String, LinkMlClass> = IndexMap::new();
                while let Some((name, class)) = map.next_entry::<String, LinkMlClass>()? {
                    if classes.insert(name.clone(), class).is_some() {
                        return Err(Error::custom(format!("duplicate class name '{name}'")));
                    }
                }
                Ok(UniqueClasses(classes))
            }
        }

        deserializer.deserialize_map(ClassesVisitor)
    }
}

#[derive(Debug, Deserialize)]
#[allow(dead_code)]
struct LinkMlSlot {
    #[serde(default)]
    range: Option<String>,
    #[serde(default)]
    required: Option<bool>,
    #[serde(default)]
    multivalued: Option<bool>,
    #[serde(default)]
    slot_uri: Option<String>,
    #[serde(default)]
    annotations: LinkMlAnnotations,
}

#[derive(Debug, Default)]
struct LinkMlAnnotations {
    relationship_properties: Option<RelPropertiesAnnotation>,
}

impl<'de> Deserialize<'de> for LinkMlAnnotations {
    fn deserialize<D>(deserializer: D) -> std::result::Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct AnnotationsVisitor;

        impl<'de> Visitor<'de> for AnnotationsVisitor {
            type Value = LinkMlAnnotations;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("a mapping of LinkML annotations")
            }

            fn visit_map<A>(self, mut map: A) -> std::result::Result<Self::Value, A::Error>
            where
                A: MapAccess<'de>,
            {
                let mut relationship_properties = None;
                while let Some(key) = map.next_key::<String>()? {
                    if key == "relationship_properties" {
                        if relationship_properties.is_some() {
                            return Err(Error::custom(
                                "duplicate 'relationship_properties' annotation",
                            ));
                        }
                        relationship_properties =
                            Some(map.next_value::<RelPropertiesAnnotation>()?);
                    } else {
                        let _ = map.next_value::<IgnoredAny>()?;
                    }
                }
                Ok(LinkMlAnnotations {
                    relationship_properties,
                })
            }
        }

        deserializer.deserialize_map(AnnotationsVisitor)
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct LinkMlRelProperty {
    #[serde(default)]
    range: Option<String>,
    #[serde(default)]
    datatype: Option<String>,
    #[serde(default)]
    required: Option<bool>,
    #[serde(default)]
    slot_uri: Option<String>,
    #[serde(default)]
    iri: Option<String>,
    #[serde(default)]
    #[allow(dead_code)]
    description: Option<String>,
}

#[derive(Debug, Default)]
struct RelPropertiesAnnotation(IndexMap<String, LinkMlRelProperty>);

impl<'de> Deserialize<'de> for RelPropertiesAnnotation {
    fn deserialize<D>(deserializer: D) -> std::result::Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        enum TagOrProp {
            Tag(String),
            Prop(LinkMlRelProperty),
        }

        impl<'de> Deserialize<'de> for TagOrProp {
            fn deserialize<D2>(deserializer: D2) -> std::result::Result<Self, D2::Error>
            where
                D2: serde::Deserializer<'de>,
            {
                struct TagOrPropVisitor;

                impl<'de> Visitor<'de> for TagOrPropVisitor {
                    type Value = TagOrProp;

                    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                        f.write_str("an annotation tag string or a relationship property mapping")
                    }

                    fn visit_str<E>(self, v: &str) -> std::result::Result<Self::Value, E>
                    where
                        E: Error,
                    {
                        Ok(TagOrProp::Tag(v.to_string()))
                    }

                    fn visit_string<E>(self, v: String) -> std::result::Result<Self::Value, E>
                    where
                        E: Error,
                    {
                        Ok(TagOrProp::Tag(v))
                    }

                    fn visit_map<A>(self, map: A) -> std::result::Result<Self::Value, A::Error>
                    where
                        A: MapAccess<'de>,
                    {
                        let prop = LinkMlRelProperty::deserialize(MapAccessDeserializer::new(map))?;
                        Ok(TagOrProp::Prop(prop))
                    }
                }

                deserializer.deserialize_any(TagOrPropVisitor)
            }
        }

        enum ScalarOrProp {
            String(String),
            Bool(bool),
            Null,
            Prop(LinkMlRelProperty),
        }

        impl<'de> Deserialize<'de> for ScalarOrProp {
            fn deserialize<D2>(deserializer: D2) -> std::result::Result<Self, D2::Error>
            where
                D2: serde::Deserializer<'de>,
            {
                struct ScalarOrPropVisitor;

                impl<'de> Visitor<'de> for ScalarOrPropVisitor {
                    type Value = ScalarOrProp;

                    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                        f.write_str(
                            "a relationship property field value or a property definition mapping",
                        )
                    }

                    fn visit_str<E>(self, v: &str) -> std::result::Result<Self::Value, E>
                    where
                        E: Error,
                    {
                        Ok(ScalarOrProp::String(v.to_string()))
                    }

                    fn visit_string<E>(self, v: String) -> std::result::Result<Self::Value, E>
                    where
                        E: Error,
                    {
                        Ok(ScalarOrProp::String(v))
                    }

                    fn visit_bool<E>(self, v: bool) -> std::result::Result<Self::Value, E>
                    where
                        E: Error,
                    {
                        Ok(ScalarOrProp::Bool(v))
                    }

                    fn visit_unit<E>(self) -> std::result::Result<Self::Value, E>
                    where
                        E: Error,
                    {
                        Ok(ScalarOrProp::Null)
                    }

                    fn visit_none<E>(self) -> std::result::Result<Self::Value, E>
                    where
                        E: Error,
                    {
                        Ok(ScalarOrProp::Null)
                    }

                    fn visit_map<A>(self, map: A) -> std::result::Result<Self::Value, A::Error>
                    where
                        A: MapAccess<'de>,
                    {
                        let prop = LinkMlRelProperty::deserialize(MapAccessDeserializer::new(map))?;
                        Ok(ScalarOrProp::Prop(prop))
                    }
                }

                deserializer.deserialize_any(ScalarOrPropVisitor)
            }
        }

        fn apply_rel_prop_field<E: Error>(
            prop: &mut LinkMlRelProperty,
            key: &str,
            val: ScalarOrProp,
        ) -> std::result::Result<(), E> {
            match key {
                "range" => match val {
                    ScalarOrProp::String(s) => prop.range = Some(s),
                    ScalarOrProp::Null => prop.range = None,
                    _ => return Err(Error::custom("field 'range' must be a string")),
                },
                "datatype" => match val {
                    ScalarOrProp::String(s) => prop.datatype = Some(s),
                    ScalarOrProp::Null => prop.datatype = None,
                    _ => return Err(Error::custom("field 'datatype' must be a string")),
                },
                "required" => match val {
                    ScalarOrProp::Bool(b) => prop.required = Some(b),
                    ScalarOrProp::Null => prop.required = None,
                    _ => return Err(Error::custom("field 'required' must be a boolean")),
                },
                "slot_uri" => match val {
                    ScalarOrProp::String(s) => prop.slot_uri = Some(s),
                    ScalarOrProp::Null => prop.slot_uri = None,
                    _ => return Err(Error::custom("field 'slot_uri' must be a string")),
                },
                "iri" => match val {
                    ScalarOrProp::String(s) => prop.iri = Some(s),
                    ScalarOrProp::Null => prop.iri = None,
                    _ => return Err(Error::custom("field 'iri' must be a string")),
                },
                "description" => match val {
                    ScalarOrProp::String(s) => prop.description = Some(s),
                    ScalarOrProp::Null => prop.description = None,
                    _ => return Err(Error::custom("field 'description' must be a string")),
                },
                other => {
                    return Err(Error::custom(format!(
                        "unknown field `{other}`, expected one of `range`, `datatype`, `required`, `slot_uri`, `iri`, `description`"
                    )));
                }
            }
            Ok(())
        }

        enum ValueOrProp {
            EmptyMap,
            DirectProp(LinkMlRelProperty),
            AnnotationValue(IndexMap<String, LinkMlRelProperty>),
        }

        impl<'de> Deserialize<'de> for ValueOrProp {
            fn deserialize<D2>(deserializer: D2) -> std::result::Result<Self, D2::Error>
            where
                D2: serde::Deserializer<'de>,
            {
                struct ValueOrPropVisitor;

                impl<'de> Visitor<'de> for ValueOrPropVisitor {
                    type Value = ValueOrProp;

                    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                        f.write_str("a mapping of relationship properties or a property definition")
                    }

                    fn visit_map<A>(self, mut map: A) -> std::result::Result<Self::Value, A::Error>
                    where
                        A: MapAccess<'de>,
                    {
                        let Some((first_key, first_val)) =
                            map.next_entry::<String, ScalarOrProp>()?
                        else {
                            return Ok(ValueOrProp::EmptyMap);
                        };
                        match first_val {
                            ScalarOrProp::Prop(first_prop) => {
                                let mut props = IndexMap::new();
                                props.insert(first_key, first_prop);
                                while let Some((k, p)) =
                                    map.next_entry::<String, LinkMlRelProperty>()?
                                {
                                    if props.insert(k.clone(), p).is_some() {
                                        return Err(Error::custom(format!(
                                            "duplicate relationship property '{k}'"
                                        )));
                                    }
                                }
                                Ok(ValueOrProp::AnnotationValue(props))
                            }
                            scalar => {
                                let mut prop = LinkMlRelProperty::default();
                                let mut seen = std::collections::HashSet::new();
                                seen.insert(first_key.clone());
                                apply_rel_prop_field(&mut prop, &first_key, scalar)?;
                                while let Some((k, v)) = map.next_entry::<String, ScalarOrProp>()? {
                                    if !seen.insert(k.clone()) {
                                        return Err(Error::custom(format!(
                                            "duplicate field `{k}` on relationship property"
                                        )));
                                    }
                                    apply_rel_prop_field(&mut prop, &k, v)?;
                                }
                                Ok(ValueOrProp::DirectProp(prop))
                            }
                        }
                    }
                }

                deserializer.deserialize_map(ValueOrPropVisitor)
            }
        }

        struct RelPropsVisitor;

        impl<'de> Visitor<'de> for RelPropsVisitor {
            type Value = RelPropertiesAnnotation;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("a mapping of relationship property names to definitions")
            }

            fn visit_map<A>(self, mut map: A) -> std::result::Result<Self::Value, A::Error>
            where
                A: MapAccess<'de>,
            {
                let mut saw_tag: Option<String> = None;
                let mut annotation_value: Option<IndexMap<String, LinkMlRelProperty>> = None;
                let mut empty_value = false;
                let mut direct_props: IndexMap<String, LinkMlRelProperty> = IndexMap::new();

                while let Some(key) = map.next_key::<String>()? {
                    if key == "tag" {
                        match map.next_value::<TagOrProp>()? {
                            TagOrProp::Tag(tag) => {
                                if saw_tag.is_some() {
                                    return Err(Error::custom(
                                        "duplicate 'tag' in relationship_properties annotation",
                                    ));
                                }
                                saw_tag = Some(tag);
                            }
                            TagOrProp::Prop(prop) => {
                                if direct_props.insert(key.clone(), prop).is_some() {
                                    return Err(Error::custom(format!(
                                        "duplicate relationship property '{key}'"
                                    )));
                                }
                            }
                        }
                    } else if key == "value" {
                        match map.next_value::<ValueOrProp>()? {
                            ValueOrProp::EmptyMap => {
                                if empty_value
                                    || annotation_value.is_some()
                                    || direct_props.contains_key("value")
                                {
                                    return Err(Error::custom(
                                        "duplicate 'value' in relationship_properties",
                                    ));
                                }
                                empty_value = true;
                            }
                            ValueOrProp::AnnotationValue(props) => {
                                if annotation_value.is_some() || empty_value {
                                    return Err(Error::custom(
                                        "duplicate 'value' in relationship_properties annotation",
                                    ));
                                }
                                annotation_value = Some(props);
                            }
                            ValueOrProp::DirectProp(prop) => {
                                if direct_props.insert(key.clone(), prop).is_some() || empty_value {
                                    return Err(Error::custom(format!(
                                        "duplicate relationship property '{key}'"
                                    )));
                                }
                            }
                        }
                    } else {
                        let prop = map.next_value::<LinkMlRelProperty>()?;
                        if direct_props.insert(key.clone(), prop).is_some() {
                            return Err(Error::custom(format!(
                                "duplicate relationship property '{key}'"
                            )));
                        }
                    }
                }

                if let Some(tag) = saw_tag {
                    if tag != "relationship_properties" {
                        return Err(Error::custom(format!(
                            "invalid annotation tag '{tag}' for relationship_properties"
                        )));
                    }
                    if !direct_props.is_empty() {
                        return Err(Error::custom(
                            "cannot mix annotation object fields with direct relationship properties",
                        ));
                    }
                    if let Some(props) = annotation_value {
                        return Ok(RelPropertiesAnnotation(props));
                    }
                    if empty_value {
                        return Ok(RelPropertiesAnnotation(IndexMap::new()));
                    }
                    return Err(Error::custom(
                        "relationship_properties annotation object is missing 'value'",
                    ));
                }

                if let Some(props) = annotation_value {
                    if !direct_props.is_empty() {
                        return Err(Error::custom(
                            "cannot mix annotation 'value' object with direct relationship properties",
                        ));
                    }
                    return Ok(RelPropertiesAnnotation(props));
                }

                if empty_value {
                    direct_props.insert("value".into(), LinkMlRelProperty::default());
                }

                Ok(RelPropertiesAnnotation(direct_props))
            }
        }

        deserializer.deserialize_map(RelPropsVisitor)
    }
}

pub struct LinkMlAdapter;

impl OntologyAdapter for LinkMlAdapter {
    fn name(&self) -> &'static str {
        "linkml"
    }

    fn detect(source: &[u8], path_hint: Option<&str>) -> bool {
        if path_hint.is_some_and(|p| p.ends_with(".linkml.yaml") || p.ends_with(".linkml.yml")) {
            return true;
        }
        let text = String::from_utf8_lossy(source);
        text.contains("linkml_version:") || (text.contains("classes:") && text.contains("slots:"))
    }

    fn parse(source: &[u8]) -> Result<CanonicalOntology> {
        let schema: LinkMlSchema = serde_yaml::from_slice(source)?;
        let mut classes = Vec::new();
        let mut properties = Vec::new();
        let mut relationships = Vec::new();
        let default_range = schema.default_range.as_deref();

        // Fail closed if any declared slot carries `relationship_properties`
        // without a declared-class range (even if not yet attached to a class).
        for (slot_name, slot) in &schema.slots {
            if let Some(rel_props) = &slot.annotations.relationship_properties {
                match &slot.range {
                    Some(range) if schema.classes.0.contains_key(range) => {
                        // Validate property definitions even if the slot is unused.
                        let _ = convert_rel_properties(slot_name, &rel_props.0, default_range)?;
                    }
                    Some(range) => {
                        return Err(OntographiaError::Validation(format!(
                            "slot '{slot_name}' declares relationship_properties, \
                             but its range '{range}' is not a declared class"
                        )));
                    }
                    None => {
                        let used_with_class_range = schema.classes.0.values().any(|c| {
                            c.slots.iter().any(|s| s == slot_name)
                                && c.slot_usage
                                    .get(slot_name)
                                    .and_then(|u| u.range.as_ref())
                                    .is_some_and(|r| schema.classes.0.contains_key(r))
                        });
                        if !used_with_class_range {
                            return Err(OntographiaError::Validation(format!(
                                "slot '{slot_name}' declares relationship_properties, \
                                 but has no class range"
                            )));
                        }
                    }
                }
            }
        }

        for (name, class) in &schema.classes.0 {
            classes.push(ClassDef {
                name: name.clone(),
                iri: schema.prefixes.get("linkml").map(|_| name.clone()),
                super_classes: class.is_a.clone().into_iter().collect(),
                description: class.description.clone(),
            });

            for slot_name in &class.slots {
                let slot = schema.slots.get(slot_name);
                let usage = class.slot_usage.get(slot_name);
                if slot.is_none() && usage.is_none() {
                    continue;
                }
                let range = usage
                    .and_then(|u| u.range.as_ref())
                    .or_else(|| slot.and_then(|s| s.range.as_ref()));
                let slot_uri = usage
                    .and_then(|u| u.slot_uri.as_ref())
                    .or_else(|| slot.and_then(|s| s.slot_uri.as_ref()));
                let required = usage
                    .and_then(|u| u.required)
                    .or_else(|| slot.and_then(|s| s.required));
                let slot_rel_props =
                    slot.and_then(|s| s.annotations.relationship_properties.as_ref());
                let usage_rel_props =
                    usage.and_then(|u| u.annotations.relationship_properties.as_ref());

                if let Some(range) = range {
                    if schema.classes.0.contains_key(range) {
                        let mut rel_props = match slot_rel_props {
                            Some(ann) => convert_rel_properties(slot_name, &ann.0, default_range)?,
                            None => Vec::new(),
                        };
                        if let Some(ann) = usage_rel_props {
                            for prop in convert_rel_properties(slot_name, &ann.0, default_range)? {
                                if let Some(existing) =
                                    rel_props.iter_mut().find(|p| p.name == prop.name)
                                {
                                    *existing = prop;
                                } else {
                                    rel_props.push(prop);
                                }
                            }
                        }
                        relationships.push(RelDef {
                            name: slot_name.clone(),
                            iri: slot_uri.cloned(),
                            from_class: Some(name.clone()),
                            to_class: Some(range.clone()),
                            direction: RelDirection::Out,
                            properties: rel_props,
                        });
                    } else {
                        if slot_rel_props.is_some() || usage_rel_props.is_some() {
                            return Err(OntographiaError::Validation(format!(
                                "slot '{slot_name}' declares relationship_properties, \
                                 but its range '{range}' is not a declared class"
                            )));
                        }
                        properties.push(PropertyDef {
                            name: slot_name.clone(),
                            iri: slot_uri.cloned(),
                            owner_class: name.clone(),
                            datatype: linkml_range_to_datatype(range),
                            required: required.unwrap_or(false),
                            unique: false,
                        });
                    }
                } else if slot_rel_props.is_some() || usage_rel_props.is_some() {
                    return Err(OntographiaError::Validation(format!(
                        "slot '{slot_name}' declares relationship_properties, \
                         but has no class range"
                    )));
                }
            }
        }

        Ok(CanonicalOntology {
            classes,
            relationships,
            properties,
            constraints: vec![],
            namespaces: schema.prefixes,
            source: SourceMetadata {
                format: Some("linkml".into()),
                uri: schema.id,
                version: schema.name,
            },
        })
    }

    fn supported_extensions() -> &'static [&'static str] {
        &[".linkml.yaml", ".linkml.yml"]
    }
}

fn convert_rel_properties(
    slot_name: &str,
    raw_props: &IndexMap<String, LinkMlRelProperty>,
    default_range: Option<&str>,
) -> Result<Vec<RelPropertyDef>> {
    let mut out = Vec::with_capacity(raw_props.len());
    for (prop_name, raw) in raw_props {
        if prop_name.trim().is_empty() {
            return Err(OntographiaError::Validation(format!(
                "relationship property name on slot '{slot_name}' must not be empty"
            )));
        }
        let datatype = match (&raw.range, &raw.datatype) {
            (Some(_), Some(_)) => {
                return Err(OntographiaError::Validation(format!(
                    "relationship property '{prop_name}' on slot '{slot_name}' \
                     cannot specify both 'range' and 'datatype'"
                )));
            }
            (Some(r), None) | (None, Some(r)) => {
                parse_rel_property_datatype(slot_name, prop_name, r)?
            }
            (None, None) => match default_range {
                Some(dr) => parse_rel_property_datatype(slot_name, prop_name, dr)?,
                None => Datatype::String,
            },
        };
        let iri = match (&raw.slot_uri, &raw.iri) {
            (Some(_), Some(_)) => {
                return Err(OntographiaError::Validation(format!(
                    "relationship property '{prop_name}' on slot '{slot_name}' \
                     cannot specify both 'slot_uri' and 'iri'"
                )));
            }
            (Some(u), None) | (None, Some(u)) => Some(u.clone()),
            (None, None) => None,
        };
        out.push(RelPropertyDef {
            name: prop_name.clone(),
            iri,
            datatype,
            required: raw.required.unwrap_or(false),
        });
    }
    Ok(out)
}

fn parse_rel_property_datatype(slot_name: &str, prop_name: &str, raw: &str) -> Result<Datatype> {
    match raw.to_ascii_lowercase().as_str() {
        "string" => Ok(Datatype::String),
        "integer" | "int" => Ok(Datatype::Integer),
        "float" | "double" | "decimal" => Ok(Datatype::Float),
        "boolean" | "bool" => Ok(Datatype::Boolean),
        "date" => Ok(Datatype::Date),
        "datetime" | "date_time" => Ok(Datatype::DateTime),
        "iri" | "uri" | "uriorcurie" | "curie" | "ncname" => Ok(Datatype::Iri),
        _ => Err(OntographiaError::Validation(format!(
            "unrecognised datatype '{raw}' on relationship property '{prop_name}' \
             of slot '{slot_name}'"
        ))),
    }
}

fn linkml_range_to_datatype(range: &str) -> Datatype {
    match range.to_ascii_lowercase().as_str() {
        "integer" | "int" => Datatype::Integer,
        "float" | "double" | "decimal" => Datatype::Float,
        "boolean" | "bool" => Datatype::Boolean,
        "date" => Datatype::Date,
        "datetime" | "date_time" => Datatype::DateTime,
        "iri" | "uri" | "uriorcurie" | "curie" | "ncname" => Datatype::Iri,
        _ => Datatype::String,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::load_ontology;

    fn load_linkml(yaml: &str) -> Result<CanonicalOntology> {
        load_ontology(yaml.as_bytes(), Some("fixture.linkml.yaml"))
    }

    fn err_msg(yaml: &str) -> String {
        load_linkml(yaml).unwrap_err().to_string()
    }

    #[test]
    fn parses_linkml() {
        let yaml = include_str!("../../../examples/manufacturing.linkml.yaml");
        let ont = LinkMlAdapter::parse(yaml.as_bytes()).unwrap();
        assert!(ont.classes.iter().any(|c| c.name == "Product"));
        assert!(ont.relationships.iter().all(|r| r.properties.is_empty()));
    }

    /// A repeated class name must fail instead of keeping only the last
    /// declaration (issue #188). The registry runs the same parse through
    /// `load_ontology`, so this also fails every load entry point.
    #[test]
    fn duplicate_class_name_fails_parse() {
        let yaml = "\
id: http://example.org/ontographia/check
name: check
linkml_version: 1.7.0
classes:
  Widget:
    description: first
  Widget:
    description: second
slots: {}
";
        let err = LinkMlAdapter::parse(yaml.as_bytes()).unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("duplicate class name 'Widget'"), "{msg}");
    }

    // --- Issue #218: relationship properties in LinkML.

    #[test]
    fn committed_link_evidence_linkml_example_loads() {
        let yaml = include_str!("../../../examples/link_evidence.linkml.yaml");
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
}
