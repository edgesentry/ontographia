//! Deterministic, opt-in linking of string equality filter values to ontology identifiers.

mod lookup;
mod resolve;
#[cfg(test)]
mod tests;

pub use lookup::{LookupQuery, ValueLookup};

use crate::com::{CanonicalOntology, Datatype};
use crate::intent::{FilterOp, Intent};
use crate::validate::validate_intent;
use resolve::{resolve_filter, FilterResolution};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fmt;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LinkedIntent {
    pub intent: Intent,
    pub repairs: Vec<ValueRepair>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ValueRepair {
    pub alias: String,
    pub class: String,
    pub original_property: String,
    pub new_property: String,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ValueCandidate {
    pub class: String,
    pub property: String,
    pub count: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ValueLinkFilter {
    pub alias: String,
    pub class: String,
    pub property: String,
    pub value: String,
}

/// Machine-readable value-linking failure.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ValueLinkError {
    pub code: String,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filter: Option<ValueLinkFilter>,
    #[serde(default)]
    pub candidates: Vec<ValueCandidate>,
}

impl ValueLinkError {
    fn invalid_intent(message: String) -> Self {
        Self {
            code: "invalid_intent".to_string(),
            message,
            filter: None,
            candidates: vec![],
        }
    }

    fn lookup_error(filter: ValueLinkFilter, message: String) -> Self {
        Self {
            code: "lookup_error".to_string(),
            message,
            filter: Some(filter),
            candidates: vec![],
        }
    }

    fn no_identifier_declared(filter: ValueLinkFilter, candidates: Vec<ValueCandidate>) -> Self {
        Self {
            code: "no_identifier_declared".to_string(),
            message: format!(
                "class '{}' declares no string identifier property; cannot link value {:?}",
                filter.class, filter.value
            ),
            filter: Some(filter),
            candidates,
        }
    }

    fn value_not_found(filter: ValueLinkFilter, candidates: Vec<ValueCandidate>) -> Self {
        Self {
            code: "value_not_found".to_string(),
            message: format!(
                "value {:?} does not match the declared identifier for class '{}'",
                filter.value, filter.class
            ),
            filter: Some(filter),
            candidates,
        }
    }

    fn value_ambiguous(filter: ValueLinkFilter, candidates: Vec<ValueCandidate>) -> Self {
        Self {
            code: "value_ambiguous".to_string(),
            message: format!(
                "value {:?} is ambiguous for class '{}'",
                filter.value, filter.class
            ),
            filter: Some(filter),
            candidates,
        }
    }
}

impl fmt::Display for ValueLinkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for ValueLinkError {}

/// Deterministically repair string equality filters to the class identifier,
/// or reject values that cannot be linked unambiguously.
///
/// This pass is opt-in. It validates the Intent first, only examines filters in
/// the main pattern whose alias is a node alias, and never inspects relationship
/// filters or filters inside `not_exists`.
pub fn link_values(
    ontology: &CanonicalOntology,
    mut intent: Intent,
    lookup: &dyn ValueLookup,
) -> Result<LinkedIntent, Box<ValueLinkError>> {
    if let Err(err) = validate_intent(ontology, intent.clone()) {
        return Err(Box::new(ValueLinkError::invalid_intent(err.to_string())));
    }

    let mut class_by_alias: HashMap<String, String> = HashMap::new();
    class_by_alias.insert(intent.start.alias.clone(), intent.start.class.clone());
    for step in &intent.traverse {
        class_by_alias.insert(step.to.alias.clone(), step.to.class.clone());
    }

    let mut repairs = Vec::new();
    for index in 0..intent.filter.len() {
        let (op, alias, original_property, value) = {
            let filter = &intent.filter[index];
            (
                filter.op,
                filter.alias.clone(),
                filter.property.clone(),
                filter.value.as_str().map(str::to_owned),
            )
        };
        if op != FilterOp::Eq {
            continue;
        }
        let Some(value) = value else {
            continue;
        };
        let Some(class) = class_by_alias.get(&alias).cloned() else {
            continue;
        };
        let Some(property_def) = ontology.resolve_property(&class, &original_property) else {
            continue;
        };
        if property_def.datatype != Datatype::String {
            continue;
        }

        if let FilterResolution::Repair(repair) =
            resolve_filter(ontology, lookup, alias, class, original_property, value)?
        {
            intent.filter[index].property = repair.new_property.clone();
            repairs.push(repair);
        }
    }

    Ok(LinkedIntent { intent, repairs })
}
