use indexmap::IndexMap;
use ontographia_core::com::{Datatype, RelPropertyDef};
use ontographia_core::error::{OntographiaError, Result};
use serde::de::value::MapAccessDeserializer;
use serde::de::{Error, MapAccess, Visitor};
use serde::Deserialize;

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct LinkMlRelProperty {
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
pub(super) struct RelPropertiesAnnotation(pub(super) IndexMap<String, LinkMlRelProperty>);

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

fn validate_raw_rel_property(
    slot_name: &str,
    prop_name: &str,
    raw: &LinkMlRelProperty,
) -> Result<()> {
    if prop_name.trim().is_empty() {
        return Err(OntographiaError::Validation(format!(
            "relationship property name on slot '{slot_name}' must not be empty"
        )));
    }
    if raw.range.is_some() && raw.datatype.is_some() {
        return Err(OntographiaError::Validation(format!(
            "relationship property '{prop_name}' on slot '{slot_name}' \
             cannot specify both 'range' and 'datatype'"
        )));
    }
    if raw.slot_uri.is_some() && raw.iri.is_some() {
        return Err(OntographiaError::Validation(format!(
            "relationship property '{prop_name}' on slot '{slot_name}' \
             cannot specify both 'slot_uri' and 'iri'"
        )));
    }
    Ok(())
}

pub(super) fn merge_rel_properties(
    slot_name: &str,
    base: Option<&RelPropertiesAnnotation>,
    usage: Option<&RelPropertiesAnnotation>,
) -> Result<IndexMap<String, LinkMlRelProperty>> {
    let mut merged: IndexMap<String, LinkMlRelProperty> = IndexMap::new();
    if let Some(base_ann) = base {
        for (prop_name, raw) in &base_ann.0 {
            validate_raw_rel_property(slot_name, prop_name, raw)?;
            merged.insert(prop_name.clone(), raw.clone());
        }
    }
    if let Some(usage_ann) = usage {
        for (prop_name, ov) in &usage_ann.0 {
            validate_raw_rel_property(slot_name, prop_name, ov)?;
            if let Some(existing) = merged.get_mut(prop_name) {
                if ov.range.is_some() || ov.datatype.is_some() {
                    existing.range = ov.range.clone();
                    existing.datatype = ov.datatype.clone();
                }
                if ov.slot_uri.is_some() || ov.iri.is_some() {
                    existing.slot_uri = ov.slot_uri.clone();
                    existing.iri = ov.iri.clone();
                }
                if ov.required.is_some() {
                    existing.required = ov.required;
                }
                if ov.description.is_some() {
                    existing.description = ov.description.clone();
                }
            } else {
                merged.insert(prop_name.clone(), ov.clone());
            }
        }
    }
    Ok(merged)
}

pub(super) fn convert_rel_properties(
    slot_name: &str,
    raw_props: &IndexMap<String, LinkMlRelProperty>,
    default_range: Option<&str>,
) -> Result<Vec<RelPropertyDef>> {
    let mut out = Vec::with_capacity(raw_props.len());
    for (prop_name, raw) in raw_props {
        validate_raw_rel_property(slot_name, prop_name, raw)?;
        let datatype = match (&raw.range, &raw.datatype) {
            (Some(r), None) | (None, Some(r)) => {
                parse_rel_property_datatype(slot_name, prop_name, r)?
            }
            (None, None) => match default_range {
                Some(dr) => parse_rel_property_datatype(slot_name, prop_name, dr)?,
                None => Datatype::String,
            },
            (Some(_), Some(_)) => unreachable!("validated above"),
        };
        let iri = match (&raw.slot_uri, &raw.iri) {
            (Some(u), None) | (None, Some(u)) => Some(u.clone()),
            (None, None) => None,
            (Some(_), Some(_)) => unreachable!("validated above"),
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

pub(super) fn linkml_range_to_datatype(range: &str) -> Datatype {
    match range {
        "integer" | "int" => Datatype::Integer,
        "float" | "double" | "decimal" => Datatype::Float,
        "boolean" | "bool" => Datatype::Boolean,
        "date" => Datatype::Date,
        "datetime" => Datatype::DateTime,
        "uri" | "curie" | "ncname" => Datatype::Iri,
        _ => Datatype::String,
    }
}
