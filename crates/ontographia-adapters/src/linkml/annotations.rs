use indexmap::IndexMap;
use serde::de::{Error, IgnoredAny, MapAccess, SeqAccess, Visitor};
use serde::Deserialize;

use super::rel_properties::{LinkMlRelProperty, RelPropertiesAnnotation};

#[derive(Debug, Default)]
pub(super) struct LinkMlAnnotations {
    pub(super) relationship_properties: Option<RelPropertiesAnnotation>,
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

        struct AnnotationListItem(Option<RelPropertiesAnnotation>);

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

                        if tag.as_ref().and_then(|t| t.as_deref())
                            == Some("relationship_properties")
                        {
                            if duplicate_value {
                                return Err(Error::custom(
                                    "duplicate 'value' in relationship_properties annotation",
                                ));
                            }
                            if let Some(props) = parsed_value {
                                return Ok(AnnotationListItem(Some(RelPropertiesAnnotation(
                                    props.0,
                                ))));
                            }
                            if let Some(raw_val) = buffered_value {
                                let props = UniqueRelPropsMap::deserialize(raw_val)
                                    .map_err(Error::custom)?;
                                return Ok(AnnotationListItem(Some(RelPropertiesAnnotation(
                                    props.0,
                                ))));
                            }
                            return Err(Error::custom(
                                "relationship_properties annotation object is missing 'value'",
                            ));
                        }

                        Ok(AnnotationListItem(None))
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

            fn visit_seq<A>(self, mut seq: A) -> std::result::Result<Self::Value, A::Error>
            where
                A: SeqAccess<'de>,
            {
                let mut relationship_properties = None;
                while let Some(item) = seq.next_element::<AnnotationListItem>()? {
                    if let Some(rel_props) = item.0 {
                        if relationship_properties.is_some() {
                            return Err(Error::custom(
                                "duplicate 'relationship_properties' annotation",
                            ));
                        }
                        relationship_properties = Some(rel_props);
                    }
                }
                Ok(LinkMlAnnotations {
                    relationship_properties,
                })
            }
        }

        deserializer.deserialize_any(AnnotationsVisitor)
    }
}
