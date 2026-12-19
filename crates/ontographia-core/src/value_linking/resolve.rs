use super::lookup::count_value;
use super::{ValueCandidate, ValueLinkError, ValueLinkFilter, ValueLookup, ValueRepair};
use crate::com::{CanonicalOntology, Datatype};

pub(super) enum FilterResolution {
    Unchanged,
    Repair(ValueRepair),
}

pub(super) fn resolve_filter(
    ontology: &CanonicalOntology,
    lookup: &dyn ValueLookup,
    alias: String,
    class: String,
    original_property: String,
    value: String,
) -> Result<FilterResolution, Box<ValueLinkError>> {
    let link_filter = ValueLinkFilter {
        alias: alias.clone(),
        class: class.clone(),
        property: original_property.clone(),
        value: value.clone(),
    };

    let chosen_count = count_value(lookup, &link_filter, &class, &original_property)?;
    if chosen_count > 0 {
        return Ok(FilterResolution::Unchanged);
    }

    // Candidate properties are restricted to string properties declared on
    // the class (including inherited declarations) and sorted by name so the
    // lookup and candidate order do not depend on ontology authoring order.
    let mut string_properties = ontology
        .properties_for_class(&class)
        .into_iter()
        .filter(|property| property.datatype == Datatype::String)
        .collect::<Vec<_>>();
    string_properties.sort_by(|left, right| left.name.cmp(&right.name));

    let identifier_properties = string_properties
        .iter()
        .filter(|property| property.identifier)
        .map(|property| property.name.clone())
        .collect::<Vec<_>>();
    let identifier = if identifier_properties.len() == 1 {
        Some(identifier_properties[0].clone())
    } else {
        None
    };

    let mut counts: Vec<(String, u64)> = Vec::with_capacity(string_properties.len());
    for property in &string_properties {
        let count = if property.name == original_property {
            chosen_count
        } else {
            count_value(lookup, &link_filter, &class, &property.name)?
        };
        counts.push((property.name.clone(), count));
    }

    let candidates = counts
        .iter()
        .filter(|(_, count)| *count > 0)
        .map(|(property, count)| ValueCandidate {
            class: class.clone(),
            property: property.clone(),
            count: *count,
        })
        .collect::<Vec<_>>();

    let identifier_count = identifier
        .as_ref()
        .and_then(|id| counts.iter().find(|(property, _)| property == id))
        .map(|(_, count)| *count)
        .unwrap_or(0);
    let non_identifier_positive = identifier.as_ref().is_some_and(|id| {
        counts
            .iter()
            .any(|(property, count)| property != id && *count > 0)
    });

    let can_repair = identifier.as_ref().is_some_and(|id| {
        id != &original_property && identifier_count == 1 && !non_identifier_positive
    });
    let repair_identifier = if can_repair { identifier } else { None };
    if let Some(identifier_property) = repair_identifier {
        return Ok(FilterResolution::Repair(ValueRepair {
            alias,
            class,
            original_property,
            new_property: identifier_property,
            value,
        }));
    }

    if identifier_properties.is_empty() {
        return Err(Box::new(ValueLinkError::no_identifier_declared(
            link_filter,
            candidates,
        )));
    }

    let ambiguous = identifier_count > 1 || (identifier_count == 1 && non_identifier_positive);
    if ambiguous {
        return Err(Box::new(ValueLinkError::value_ambiguous(
            link_filter,
            candidates,
        )));
    }
    Err(Box::new(ValueLinkError::value_not_found(
        link_filter,
        candidates,
    )))
}
