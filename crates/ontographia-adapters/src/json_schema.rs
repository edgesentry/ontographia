//! Minimal JSON Schema adapter projecting `$defs` / `properties` / `required` /
//! internal `$ref` / `enum` and the four explicit metadata extensions
//! (`x-qudt-unit`, `x-ucum-code`, `x-irdi`, `x-exact-mappings`) into COM.
//!
//! Unsupported schema combinators, external `$ref`s, and malformed metadata
//! fail closed with `OntographiaError::Validation` naming the offending JSON
//! pointer path.

use std::collections::HashSet;

use indexmap::IndexMap;
use ontographia_core::com::{
    CanonicalOntology, ClassDef, Constraint, ConstraintKind, Datatype, PropertyDef, RelDef,
    RelDirection, SourceMetadata, UnitMetadata,
};
use ontographia_core::error::{OntographiaError, Result};
use serde_json::{Map, Value};

use crate::registry::OntologyAdapter;

pub struct JsonSchemaAdapter;

const UNSUPPORTED_KEYWORDS: &[&str] = &[
    "allOf",
    "anyOf",
    "oneOf",
    "not",
    "if",
    "then",
    "else",
    "patternProperties",
];

impl OntologyAdapter for JsonSchemaAdapter {
    fn name(&self) -> &'static str {
        "json_schema"
    }

    fn detect(source: &[u8], path_hint: Option<&str>) -> bool {
        let Ok(value) = serde_json::from_slice::<Value>(source) else {
            return false;
        };
        let Some(obj) = value.as_object() else {
            return false;
        };
        // Never claim JSON-LD documents even if called out of registry order.
        if obj.contains_key("@context") || obj.contains_key("@graph") {
            return false;
        }
        if path_hint.is_some_and(|p| p.ends_with(".schema.json")) {
            return true;
        }
        if obj
            .get("$schema")
            .and_then(Value::as_str)
            .is_some_and(|s| s.contains("json-schema.org"))
        {
            return true;
        }
        obj.get("$defs").is_some_and(Value::is_object)
            || obj.get("definitions").is_some_and(Value::is_object)
    }

    fn parse(source: &[u8]) -> Result<CanonicalOntology> {
        let value: Value = serde_json::from_slice(source)?;
        let root = value.as_object().ok_or_else(|| {
            OntographiaError::Validation("JSON Schema root must be a JSON object".into())
        })?;

        reject_unsupported_keywords(root, "#")?;

        let (defs_key, defs) = if let Some(v) = root.get("$defs") {
            let map = v.as_object().ok_or_else(|| {
                OntographiaError::Validation("#/$defs must be a JSON object".into())
            })?;
            ("$defs", map)
        } else if let Some(v) = root.get("definitions") {
            let map = v.as_object().ok_or_else(|| {
                OntographiaError::Validation("#/definitions must be a JSON object".into())
            })?;
            ("definitions", map)
        } else {
            return Err(OntographiaError::Validation(
                "JSON Schema must declare '$defs' or 'definitions'".into(),
            ));
        };

        let mut classes = Vec::new();
        let mut properties = Vec::new();
        let mut constraints = Vec::new();
        let mut rel_uses: Vec<(String, String, String)> = Vec::new();

        for (class_name, def_val) in defs {
            let def_path = format!("#/{defs_key}/{class_name}");
            let def_obj = def_val.as_object().ok_or_else(|| {
                OntographiaError::Validation(format!("{def_path} must be a JSON object"))
            })?;

            reject_unsupported_keywords(def_obj, &def_path)?;

            if let Some(ty) = def_obj.get("type") {
                if ty.as_str() != Some("object") {
                    return Err(OntographiaError::Validation(format!(
                        "{def_path}/type must be 'object' for class definitions"
                    )));
                }
            }

            let description = optional_string(def_obj, "description", &def_path)?;
            let irdi = optional_token(def_obj, "x-irdi", &def_path)?;
            let exact_mappings = optional_token_list(def_obj, "x-exact-mappings", &def_path)?;

            classes.push(ClassDef {
                name: class_name.clone(),
                iri: None,
                super_classes: vec![],
                description,
                irdi,
                exact_mappings,
            });

            let props_map = match def_obj.get("properties") {
                Some(v) => v.as_object().ok_or_else(|| {
                    OntographiaError::Validation(format!(
                        "{def_path}/properties must be a JSON object"
                    ))
                })?,
                None => continue,
            };

            let required_set = parse_required(def_obj, props_map, &def_path)?;

            for (prop_name, prop_val) in props_map {
                let prop_path = format!("{def_path}/properties/{prop_name}");
                let prop_obj = prop_val.as_object().ok_or_else(|| {
                    OntographiaError::Validation(format!("{prop_path} must be a JSON object"))
                })?;

                reject_unsupported_keywords(prop_obj, &prop_path)?;

                if let Some(ref_str) = prop_obj.get("$ref") {
                    let target = parse_internal_ref(ref_str, defs, &format!("{prop_path}/$ref"))?;
                    rel_uses.push((prop_name.clone(), class_name.clone(), target));
                    continue;
                }

                if prop_obj.get("type").and_then(Value::as_str) == Some("array") {
                    if let Some(items_val) = prop_obj.get("items") {
                        let items_obj = items_val.as_object().ok_or_else(|| {
                            OntographiaError::Validation(format!(
                                "{prop_path}/items must be a JSON object"
                            ))
                        })?;
                        reject_unsupported_keywords(items_obj, &format!("{prop_path}/items"))?;
                        if let Some(ref_str) = items_obj.get("$ref") {
                            let target = parse_internal_ref(
                                ref_str,
                                defs,
                                &format!("{prop_path}/items/$ref"),
                            )?;
                            rel_uses.push((prop_name.clone(), class_name.clone(), target));
                            continue;
                        }
                        return Err(OntographiaError::Validation(format!(
                            "{prop_path}/items must use internal '$ref' in the minimal subset"
                        )));
                    }
                    return Err(OntographiaError::Validation(format!(
                        "{prop_path} has type 'array' without 'items'"
                    )));
                }

                let datatype = parse_scalar_datatype(prop_obj, &prop_path)?;
                let qudt_uri = optional_token(prop_obj, "x-qudt-unit", &prop_path)?;
                let ucum_code = optional_token(prop_obj, "x-ucum-code", &prop_path)?;
                let unit = if qudt_uri.is_some() || ucum_code.is_some() {
                    Some(UnitMetadata {
                        qudt_uri,
                        ucum_code,
                    })
                } else {
                    None
                };
                let irdi = optional_token(prop_obj, "x-irdi", &prop_path)?;
                let exact_mappings = optional_token_list(prop_obj, "x-exact-mappings", &prop_path)?;

                properties.push(PropertyDef {
                    name: prop_name.clone(),
                    iri: None,
                    owner_class: class_name.clone(),
                    datatype,
                    required: required_set.contains(prop_name.as_str()),
                    unique: false,
                    identifier: false,
                    unit,
                    irdi,
                    exact_mappings,
                });

                if let Some(enum_val) = prop_obj.get("enum") {
                    let values = enum_val.as_array().ok_or_else(|| {
                        OntographiaError::Validation(format!(
                            "{prop_path}/enum must be a JSON array"
                        ))
                    })?;
                    constraints.push(Constraint {
                        kind: ConstraintKind::In,
                        target_class: class_name.clone(),
                        property: Some(prop_name.clone()),
                        value: Some(Value::Array(values.clone())),
                    });
                }
            }
        }

        let relationships = build_relationships(rel_uses);

        Ok(CanonicalOntology {
            classes,
            relationships,
            properties,
            constraints,
            namespaces: IndexMap::new(),
            source: SourceMetadata {
                format: Some("json_schema".into()),
                uri: optional_string(root, "$id", "#")?,
                version: optional_string(root, "title", "#")?,
            },
        })
    }

    fn supported_extensions() -> &'static [&'static str] {
        &[".schema.json"]
    }
}

fn build_relationships(uses: Vec<(String, String, String)>) -> Vec<RelDef> {
    let mut use_count: IndexMap<String, usize> = IndexMap::new();
    for (prop_name, _, _) in &uses {
        *use_count.entry(prop_name.clone()).or_insert(0) += 1;
    }
    let mut taken: HashSet<String> = HashSet::new();
    for (prop_name, _, _) in &uses {
        if use_count.get(prop_name) == Some(&1) {
            taken.insert(prop_name.clone());
        }
    }

    let mut relationships = Vec::new();
    for (prop_name, from_class, to_class) in uses {
        let name = if use_count.get(&prop_name) == Some(&1) {
            prop_name
        } else {
            let base = format!("{prop_name}_{from_class}");
            let mut candidate = base.clone();
            let mut suffix = 2;
            while taken.contains(&candidate) {
                candidate = format!("{base}_{suffix}");
                suffix += 1;
            }
            candidate
        };
        taken.insert(name.clone());
        relationships.push(RelDef {
            name,
            iri: None,
            from_class: Some(from_class),
            to_class: Some(to_class),
            direction: RelDirection::Out,
            properties: vec![],
        });
    }
    relationships
}

fn reject_unsupported_keywords(obj: &Map<String, Value>, path: &str) -> Result<()> {
    for kw in UNSUPPORTED_KEYWORDS {
        if obj.contains_key(*kw) {
            return Err(OntographiaError::Validation(format!(
                "unsupported JSON Schema keyword '{kw}' at {path}/{kw}"
            )));
        }
    }
    if let Some(ap) = obj.get("additionalProperties") {
        if ap.is_object() {
            return Err(OntographiaError::Validation(format!(
                "unsupported schema-valued 'additionalProperties' at {path}/additionalProperties"
            )));
        }
    }
    Ok(())
}

fn parse_required(
    def_obj: &Map<String, Value>,
    props_map: &Map<String, Value>,
    def_path: &str,
) -> Result<HashSet<String>> {
    let mut set = HashSet::new();
    let Some(req_val) = def_obj.get("required") else {
        return Ok(set);
    };
    let arr = req_val.as_array().ok_or_else(|| {
        OntographiaError::Validation(format!("{def_path}/required must be a JSON array"))
    })?;
    for (idx, item) in arr.iter().enumerate() {
        let key = item.as_str().ok_or_else(|| {
            OntographiaError::Validation(format!("{def_path}/required/{idx} must be a string"))
        })?;
        if !props_map.contains_key(key) {
            return Err(OntographiaError::Validation(format!(
                "{def_path}/required references undeclared property '{key}'"
            )));
        }
        set.insert(key.to_string());
    }
    Ok(set)
}

fn parse_internal_ref(ref_val: &Value, defs: &Map<String, Value>, path: &str) -> Result<String> {
    let ref_str = ref_val
        .as_str()
        .ok_or_else(|| OntographiaError::Validation(format!("{path} must be a string")))?;
    let target = ref_str
        .strip_prefix("#/$defs/")
        .or_else(|| ref_str.strip_prefix("#/definitions/"))
        .ok_or_else(|| {
            OntographiaError::Validation(format!(
                "external or unsupported '$ref' '{ref_str}' at {path}; only '#/$defs/<Name>' \
                 and '#/definitions/<Name>' are allowed"
            ))
        })?;
    if !defs.contains_key(target) {
        return Err(OntographiaError::Validation(format!(
            "undeclared '$ref' target '{target}' at {path}"
        )));
    }
    Ok(target.to_string())
}

fn parse_scalar_datatype(prop_obj: &Map<String, Value>, path: &str) -> Result<Datatype> {
    let format = prop_obj.get("format").and_then(Value::as_str);
    let ty = match prop_obj.get("type") {
        Some(v) => v.as_str().ok_or_else(|| {
            OntographiaError::Validation(format!(
                "{path}/type must be a string (union types are unsupported)"
            ))
        })?,
        None => {
            if prop_obj.contains_key("enum") {
                return Ok(Datatype::String);
            }
            return Err(OntographiaError::Validation(format!(
                "{path} must declare 'type', '$ref', or 'enum'"
            )));
        }
    };
    match (ty, format) {
        ("string", Some("date")) => Ok(Datatype::Date),
        ("string", Some("date-time")) => Ok(Datatype::DateTime),
        ("string", Some("uri")) => Ok(Datatype::Iri),
        ("string", _) => Ok(Datatype::String),
        ("integer", _) => Ok(Datatype::Integer),
        ("number", _) => Ok(Datatype::Float),
        ("boolean", _) => Ok(Datatype::Boolean),
        (other, _) => Err(OntographiaError::Validation(format!(
            "unsupported JSON Schema property type '{other}' at {path}/type"
        ))),
    }
}

fn optional_string(obj: &Map<String, Value>, key: &str, path: &str) -> Result<Option<String>> {
    let Some(val) = obj.get(key) else {
        return Ok(None);
    };
    let s = val
        .as_str()
        .ok_or_else(|| OntographiaError::Validation(format!("{path}/{key} must be a string")))?;
    Ok(Some(s.to_string()))
}

fn optional_token(obj: &Map<String, Value>, key: &str, path: &str) -> Result<Option<String>> {
    let Some(s) = optional_string(obj, key, path)? else {
        return Ok(None);
    };
    if s.is_empty() || s.chars().any(char::is_whitespace) {
        return Err(OntographiaError::Validation(format!(
            "invalid '{key}' value '{s}' at {path}/{key}; must be non-empty with no whitespace"
        )));
    }
    Ok(Some(s))
}

fn optional_token_list(obj: &Map<String, Value>, key: &str, path: &str) -> Result<Vec<String>> {
    let Some(val) = obj.get(key) else {
        return Ok(Vec::new());
    };
    let arr = val.as_array().ok_or_else(|| {
        OntographiaError::Validation(format!("{path}/{key} must be a JSON array of strings"))
    })?;
    let mut out = Vec::with_capacity(arr.len());
    for (idx, item) in arr.iter().enumerate() {
        let s = item.as_str().ok_or_else(|| {
            OntographiaError::Validation(format!("{path}/{key}/{idx} must be a string"))
        })?;
        if s.is_empty() || s.chars().any(char::is_whitespace) {
            return Err(OntographiaError::Validation(format!(
                "invalid '{key}' element '{s}' at {path}/{key}/{idx}; must be non-empty with no \
                 whitespace"
            )));
        }
        out.push(s.to_string());
    }
    Ok(out)
}
