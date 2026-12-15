use crate::linkml::LinkMlAdapter;
use crate::registry::OntologyAdapter;

#[test]
fn parses_linkml() {
    let yaml = include_str!("../../../../../examples/manufacturing.linkml.yaml");
    let ont = LinkMlAdapter::parse(yaml.as_bytes()).unwrap();
    assert!(ont.classes.iter().any(|c| c.name == "Product"));
    assert!(ont.relationships.iter().all(|r| r.properties.is_empty()));
}

/// A repeated class name must fail instead of keeping only the last
/// declaration (issue #188). The registry runs the same parse through
/// `load_ontology`, so this also fails every load entry point.
#[test]
fn duplicate_class_name_fails_parse() {
    let yaml = "\
id: http://example.org/ontographia/check
name: check
linkml_version: 1.7.0
classes:
  Widget:
    description: first
  Widget:
    description: second
slots: {}
";
    let err = LinkMlAdapter::parse(yaml.as_bytes()).unwrap_err();
    let msg = err.to_string();
    assert!(msg.contains("duplicate class name 'Widget'"), "{msg}");
}
