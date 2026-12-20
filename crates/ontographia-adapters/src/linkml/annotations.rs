use indexmap::IndexMap;
use serde::de::{Error, IgnoredAny, MapAccess, SeqAccess, Visitor};
use serde::Deserialize;

use super::rel_properties::{LinkMlRelProperty, RelPropertiesAnnotation};

#[derive(Debug, Default)]
pub(super) struct LinkMlAnnotations {
    pub(super) relationship_properties: Option<RelPropertiesAnnotation>,
    pub(super) irdi: Option<String>,
    pub(super) qudt_uri: Option<String>,
}

impl<'de> Deserialize<'de> for LinkMlAnnotations {
    fn deserialize<D>(deserializer: D) -> std::result::Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct UniqueRelPropsMap(IndexMap<String, LinkMlRelProperty>);

        impl<'de> Deserialize<'de> for UniqueRelPropsMap {
            fn deserialize<D2>(deserializer: D2) -> std::result::Result<Self, D2::Error>
            where
                D2: serde::Deserializer<'de>,
            {
                struct MapVisitor;

                impl<'de> Visitor<'de> for MapVisitor {
                    type Value = UniqueRelPropsMap;

                    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                        f.write_str("a mapping of relationship property names to definitions")
                    }

                    fn visit_map<A>(self, mut map: A) -> std::result::Result<Self::Value, A::Error>
                    where
                        A: MapAccess<'de>,
                    {
                        let mut props = IndexMap::new();
                        while let Some((k, p)) = map.next_entry::<String, LinkMlRelProperty>()? {
                            if props.insert(k.clone(), p).is_some() {
                                return Err(Error::custom(format!(
                                    "duplicate relationship property '{k}'"
                                )));
                            }
                        }
                        Ok(UniqueRelPropsMap(props))
                    }
                }

                deserializer.deserialize_map(MapVisitor)
            }
        }

        enum AnnotationValue {
            RelProps(RelPropertiesAnnotation),
            Irdi(String),
            QudtUri(String),
        }

        struct AnnotationListItem(Option<AnnotationValue>);

        impl<'de> Deserialize<'de> for AnnotationListItem {
            fn deserialize<D2>(deserializer: D2) -> std::result::Result<Self, D2::Error>
            where
                D2: serde::Deserializer<'de>,
            {
                struct ItemVisitor;

                impl<'de> Visitor<'de> for ItemVisitor {
                    type Value = AnnotationListItem;

                    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                        f.write_str("a LinkML annotation entry")
                    }

                    fn visit_bool<E>(self, _: bool) -> std::result::Result<Self::Value, E> {
                        Ok(AnnotationListItem(None))
                    }

                    fn visit_i64<E>(self, _: i64) -> std::result::Result<Self::Value, E> {
                        Ok(AnnotationListItem(None))
                    }

                    fn visit_u64<E>(self, _: u64) -> std::result::Result<Self::Value, E> {
                        Ok(AnnotationListItem(None))
                    }

                    fn visit_f64<E>(self, _: f64) -> std::result::Result<Self::Value, E> {
                        Ok(AnnotationListItem(None))
                    }

                    fn visit_str<E>(self, _: &str) -> std::result::Result<Self::Value, E> {
                        Ok(AnnotationListItem(None))
                    }

                    fn visit_unit<E>(self) -> std::result::Result<Self::Value, E> {
                        Ok(AnnotationListItem(None))
                    }

                    fn visit_none<E>(self) -> std::result::Result<Self::Value, E> {
                        Ok(AnnotationListItem(None))
                    }

                    fn visit_seq<A>(self, mut seq: A) -> std::result::Result<Self::Value, A::Error>
                    where
                        A: SeqAccess<'de>,
                    {
                        while seq.next_element::<IgnoredAny>()?.is_some() {}
                        Ok(AnnotationListItem(None))
                    }

                    fn visit_map<A>(self, mut map: A) -> std::result::Result<Self::Value, A::Error>
                    where
                        A: MapAccess<'de>,
                    {
                        let mut tag: Option<Option<String>> = None;
                        let mut parsed_value: Option<UniqueRelPropsMap> = None;
                        let mut parsed_str: Option<String> = None;
                        let mut buffered_value: Option<serde_yaml::Value> = None;
                        let mut duplicate_value = false;

                        while let Some(key) = map.next_key::<String>()? {
                            if key == "tag" {
                                let raw_tag = map.next_value::<serde_yaml::Value>()?;
                                tag = Some(raw_tag.as_str().map(str::to_string));
                            } else if key == "value" {
                                match tag.as_ref().and_then(|t| t.as_deref()) {
                                    Some("relationship_properties") => {
                                        if parsed_value.is_some() || buffered_value.is_some() {
                                            duplicate_value = true;
                                            let _ = map.next_value::<IgnoredAny>()?;
                                        } else {
                                            parsed_value =
                                                Some(map.next_value::<UniqueRelPropsMap>()?);
                                        }
                                    }
                                    Some("irdi") | Some("qudt_uri") => {
                                        if parsed_str.is_some() || buffered_value.is_some() {
                                            duplicate_value = true;
                                            let _ = map.next_value::<IgnoredAny>()?;
                                        } else {
                                            parsed_str = Some(map.next_value::<String>()?);
                                        }
                                    }
                                    Some(_) => {
                                        let _ = map.next_value::<IgnoredAny>()?;
                                    }
                                    None => {
                                        if buffered_value.is_some() {
                                            duplicate_value = true;
                                            let _ = map.next_value::<IgnoredAny>()?;
                                        } else {
                                            buffered_value =
                                                Some(map.next_value::<serde_yaml::Value>()?);
                                        }
                                    }
                                }
                            } else {
                                let _ = map.next_value::<IgnoredAny>()?;
                            }
                        }

                        match tag.as_ref().and_then(|t| t.as_deref()) {
                            Some("relationship_properties") => {
                                if duplicate_value {
                                    return Err(Error::custom(
                                        "duplicate 'value' in relationship_properties annotation",
                                    ));
                                }
                                if let Some(props) = parsed_value {
                                    return Ok(AnnotationListItem(Some(
                                        AnnotationValue::RelProps(RelPropertiesAnnotation(props.0)),
                                    )));
                                }
                                if let Some(raw_val) = buffered_value {
                                    let props = UniqueRelPropsMap::deserialize(raw_val)
                                        .map_err(Error::custom)?;
                                    return Ok(AnnotationListItem(Some(
                                        AnnotationValue::RelProps(RelPropertiesAnnotation(props.0)),
                                    )));
                                }
                                Err(Error::custom(
                                    "relationship_properties annotation object is missing 'value'",
                                ))
                            }
                            Some(tag_name @ ("irdi" | "qudt_uri")) => {
                                if duplicate_value {
                                    return Err(Error::custom(format!(
                                        "duplicate 'value' in {tag_name} annotation"
                                    )));
                                }
                                let s = if let Some(s) = parsed_str {
                                    s
                                } else if let Some(raw_val) = buffered_value {
                                    String::deserialize(raw_val).map_err(Error::custom)?
                                } else {
                                    return Err(Error::custom(format!(
                                        "{tag_name} annotation object is missing 'value'"
                                    )));
                                };
                                let v = if tag_name == "irdi" {
                                    AnnotationValue::Irdi(s)
                                } else {
                                    AnnotationValue::QudtUri(s)
                                };
                                Ok(AnnotationListItem(Some(v)))
                            }
                            _ => Ok(AnnotationListItem(None)),
                        }
                    }
                }

                deserializer.deserialize_any(ItemVisitor)
            }
        }

        struct AnnotationsVisitor;

        impl<'de> Visitor<'de> for AnnotationsVisitor {
            type Value = LinkMlAnnotations;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("a mapping or sequence of LinkML annotations")
            }

            fn visit_unit<E>(self) -> std::result::Result<Self::Value, E> {
                Ok(LinkMlAnnotations::default())
            }

            fn visit_none<E>(self) -> std::result::Result<Self::Value, E> {
                Ok(LinkMlAnnotations::default())
            }

            fn visit_map<A>(self, mut map: A) -> std::result::Result<Self::Value, A::Error>
            where
                A: MapAccess<'de>,
            {
                let mut relationship_properties = None;
                let mut irdi = None;
                let mut qudt_uri = None;
                while let Some(key) = map.next_key::<String>()? {
                    match key.as_str() {
                        "relationship_properties" => {
                            if relationship_properties.is_some() {
                                return Err(Error::custom(
                                    "duplicate 'relationship_properties' annotation",
                                ));
                            }
                            relationship_properties =
                                Some(map.next_value::<RelPropertiesAnnotation>()?);
                        }
                        "irdi" => {
                            if irdi.is_some() {
                                return Err(Error::custom("duplicate 'irdi' annotation"));
                            }
                            irdi = Some(map.next_value::<String>()?);
                        }
                        "qudt_uri" => {
                            if qudt_uri.is_some() {
                                return Err(Error::custom("duplicate 'qudt_uri' annotation"));
                            }
                            qudt_uri = Some(map.next_value::<String>()?);
                        }
                        _ => {
                            let _ = map.next_value::<IgnoredAny>()?;
                        }
                    }
                }
                Ok(LinkMlAnnotations {
                    relationship_properties,
                    irdi,
                    qudt_uri,
                })
            }

            fn visit_seq<A>(self, mut seq: A) -> std::result::Result<Self::Value, A::Error>
            where
                A: SeqAccess<'de>,
            {
                let mut relationship_properties = None;
                let mut irdi = None;
                let mut qudt_uri = None;
                while let Some(item) = seq.next_element::<AnnotationListItem>()? {
                    match item.0 {
                        Some(AnnotationValue::RelProps(rel_props)) => {
                            if relationship_properties.is_some() {
                                return Err(Error::custom(
                                    "duplicate 'relationship_properties' annotation",
                                ));
                            }
                            relationship_properties = Some(rel_props);
                        }
                        Some(AnnotationValue::Irdi(v)) => {
                            if irdi.is_some() {
                                return Err(Error::custom("duplicate 'irdi' annotation"));
                            }
                            irdi = Some(v);
                        }
                        Some(AnnotationValue::QudtUri(v)) => {
                            if qudt_uri.is_some() {
                                return Err(Error::custom("duplicate 'qudt_uri' annotation"));
                            }
                            qudt_uri = Some(v);
                        }
                        None => {}
                    }
                }
                Ok(LinkMlAnnotations {
                    relationship_properties,
                    irdi,
                    qudt_uri,
                })
            }
        }

        deserializer.deserialize_any(AnnotationsVisitor)
    }
}
