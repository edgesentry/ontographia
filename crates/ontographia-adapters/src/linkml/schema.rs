use indexmap::IndexMap;
use serde::de::{Error, MapAccess, Visitor};
use serde::Deserialize;

use super::annotations::LinkMlAnnotations;

#[derive(Debug, Deserialize)]
#[allow(dead_code)]
pub(super) struct LinkMlSchema {
    #[serde(default)]
    pub(super) id: Option<String>,
    #[serde(default)]
    pub(super) name: Option<String>,
    #[serde(default)]
    pub(super) prefixes: IndexMap<String, String>,
    #[serde(default)]
    pub(super) default_range: Option<String>,
    pub(super) classes: UniqueClasses,
    #[serde(default)]
    pub(super) slots: IndexMap<String, LinkMlSlot>,
}

#[derive(Debug, Deserialize)]
pub(super) struct LinkMlClass {
    #[serde(default)]
    pub(super) is_a: Option<String>,
    #[serde(default)]
    pub(super) slots: Vec<String>,
    #[serde(default)]
    pub(super) slot_usage: Option<IndexMap<String, Option<LinkMlSlotUsage>>>,
    #[serde(default)]
    pub(super) description: Option<String>,
    #[serde(default)]
    pub(super) exact_mappings: Vec<String>,
    #[serde(default)]
    pub(super) annotations: LinkMlAnnotations,
}

/// Only `annotations.relationship_properties`, `identifier`, and `key` are read
/// from `slot_usage` so existing LinkML schemas without them retain their exact
/// base-branch `range`, `slot_uri`, and `required` semantics.
#[derive(Debug, Default, Deserialize)]
pub(super) struct LinkMlSlotUsage {
    #[serde(default)]
    pub(super) identifier: Option<bool>,
    #[serde(default)]
    pub(super) key: Option<bool>,
    #[serde(default)]
    pub(super) annotations: LinkMlAnnotations,
}

/// LinkML `classes` mapping that rejects duplicate keys. A YAML mapping with
/// a repeated class name would otherwise keep only the last declaration, so
/// the earlier definition would silently disappear before the structural
/// check could report the clash (issue #188).
#[derive(Debug, Default)]
pub(super) struct UniqueClasses(pub(super) IndexMap<String, LinkMlClass>);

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

#[derive(Debug, Default, Deserialize)]
pub(super) struct LinkMlUnit {
    #[serde(default)]
    pub(super) ucum_code: Option<String>,
    #[serde(default)]
    pub(super) annotations: LinkMlAnnotations,
}

#[derive(Debug, Deserialize)]
#[allow(dead_code)]
pub(super) struct LinkMlSlot {
    #[serde(default)]
    pub(super) range: Option<String>,
    #[serde(default)]
    pub(super) required: Option<bool>,
    #[serde(default)]
    pub(super) identifier: Option<bool>,
    #[serde(default)]
    pub(super) key: Option<bool>,
    #[serde(default)]
    pub(super) multivalued: Option<bool>,
    #[serde(default)]
    pub(super) slot_uri: Option<String>,
    #[serde(default)]
    pub(super) unit: Option<LinkMlUnit>,
    #[serde(default)]
    pub(super) exact_mappings: Vec<String>,
    #[serde(default)]
    pub(super) annotations: LinkMlAnnotations,
}
