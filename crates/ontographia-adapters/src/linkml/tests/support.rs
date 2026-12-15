use ontographia_core::com::CanonicalOntology;
use ontographia_core::error::Result;

use crate::registry::load_ontology;

pub(super) fn load_linkml(yaml: &str) -> Result<CanonicalOntology> {
    load_ontology(yaml.as_bytes(), Some("fixture.linkml.yaml"))
}

pub(super) fn err_msg(yaml: &str) -> String {
    load_linkml(yaml).unwrap_err().to_string()
}
