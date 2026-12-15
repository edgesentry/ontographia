use crate::error::{OntographiaError, Result};

/// Machine-readable error code emitted when a return item projects a whole node
/// alias without naming a scalar property (except `aggregate: "count"`).
pub const ERR_WHOLE_NODE_RETURN: &str = "whole_node_return";

/// Cypher unquoted identifiers interpolated from Intent (`alias`, `as_name`, …).
/// Reject anything outside this grammar so hostile fragments cannot break out of
/// identifier positions in emitted Cypher.
pub fn is_safe_cypher_ident(name: &str) -> bool {
    let mut chars = name.chars();
    match chars.next() {
        Some(c) if c.is_ascii_alphabetic() || c == '_' => {}
        _ => return false,
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

pub(super) fn require_safe_ident(field: &str, name: &str) -> Result<()> {
    if is_safe_cypher_ident(name) {
        Ok(())
    } else {
        Err(OntographiaError::Validation(format!(
            "invalid Cypher identifier in {field}: {name:?} \
             (must match ^[A-Za-z_][A-Za-z0-9_]*$)"
        )))
    }
}
