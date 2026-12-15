use crate::com::CanonicalOntology;
use crate::error::{OntographiaError, Result};
use crate::intent::TraverseStep;

/// Validate one relationship hop: the relationship exists, it originates from
/// `prev_class`, the target class exists, and it accepts the target class.
///
/// Shared by the main pattern and `not_exists` sub-patterns so both keep the
/// same `direction` behaviour.
fn class_matches(ontology: &CanonicalOntology, actual: &str, expected: &str) -> bool {
    ontology.is_subclass_of(actual, expected) || actual == expected
}

pub(super) fn validate_traverse_step(
    ontology: &CanonicalOntology,
    step: &TraverseStep,
    prev_class: &str,
) -> Result<()> {
    use crate::intent::Direction;

    let rel = ontology
        .resolve_relationship(&step.relationship)
        .ok_or_else(|| {
            OntographiaError::Validation(format!("unknown relationship: {}", step.relationship))
        })?;

    if ontology.resolve_class(&step.to.class).is_none() {
        return Err(OntographiaError::Validation(format!(
            "unknown class: {}",
            step.to.class
        )));
    }

    let out_ok = rel
        .from_class
        .as_ref()
        .is_none_or(|from| class_matches(ontology, prev_class, from))
        && rel
            .to_class
            .as_ref()
            .is_none_or(|to| class_matches(ontology, &step.to.class, to));
    let in_ok = rel
        .to_class
        .as_ref()
        .is_none_or(|to| class_matches(ontology, prev_class, to))
        && rel
            .from_class
            .as_ref()
            .is_none_or(|from| class_matches(ontology, &step.to.class, from));

    let allowed = match step.direction {
        Direction::Out => out_ok,
        Direction::In => in_ok,
        Direction::Both => out_ok || in_ok,
    };
    if !allowed {
        let from = rel.from_class.as_deref().unwrap_or("(any)");
        let to = rel.to_class.as_deref().unwrap_or("(any)");
        return Err(OntographiaError::Validation(format!(
            "relationship '{}' cannot start from class '{}' with direction '{}'; \
             outbound (out) hops require current class at from_class '{from}', \
             inbound (in) hops at to_class '{to}' (both allows either end when unambiguous)",
            step.relationship,
            prev_class,
            step.direction.as_str(),
        )));
    }
    Ok(())
}
