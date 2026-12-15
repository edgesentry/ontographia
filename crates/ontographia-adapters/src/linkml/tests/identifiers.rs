use ontographia_core::com::CanonicalOntology;

use super::support::load_linkml;

#[test]
fn key_true_sets_property_unique() {
    let yaml = "\
id: https://example.org/ontographia/key-true
name: key-true
linkml_version: 1.7.0
classes:
  Part:
    slots:
      - part_number
      - serial
    slot_usage:
      serial:
        key: true
  Note:
    slots:
      - serial
slots:
  part_number:
    range: string
    key: true
  serial:
    range: string
";
    let ont = load_linkml(yaml).unwrap();
    let part_num = ont
        .properties
        .iter()
        .find(|p| p.owner_class == "Part" && p.name == "part_number")
        .unwrap();
    let part_serial = ont
        .properties
        .iter()
        .find(|p| p.owner_class == "Part" && p.name == "serial")
        .unwrap();
    let note_serial = ont
        .properties
        .iter()
        .find(|p| p.owner_class == "Note" && p.name == "serial")
        .unwrap();

    assert!(part_num.unique, "slot-level key: true must set unique");
    assert!(part_serial.unique, "slot_usage key: true must set unique");
    assert!(
        !note_serial.unique,
        "class without key: true must remain non-unique"
    );
}

#[test]
fn slot_usage_identifier_false_overrides_slot_identifier_true() {
    let yaml = "\
id: https://example.org/ontographia/slot-usage-override-false
name: slot-usage-override-false
linkml_version: 1.7.0
classes:
  Product:
    slots:
      - code
  DraftProduct:
    slots:
      - code
    slot_usage:
      code:
        identifier: false
slots:
  code:
    range: string
    identifier: true
";
    let ont = load_linkml(yaml).unwrap();
    let prod_code = ont
        .properties
        .iter()
        .find(|p| p.owner_class == "Product" && p.name == "code")
        .unwrap();
    let draft_code = ont
        .properties
        .iter()
        .find(|p| p.owner_class == "DraftProduct" && p.name == "code")
        .unwrap();

    assert!(prod_code.unique, "slot-level identifier: true must apply");
    assert!(
        !draft_code.unique,
        "slot_usage identifier: false must override slot-level identifier: true"
    );
}

#[test]
fn identifier_false_with_key_true_sets_property_unique() {
    let yaml = "\
id: https://example.org/ontographia/identifier-false-key-true
name: identifier-false-key-true
linkml_version: 1.7.0
classes:
  Part:
    slots:
      - sku
      - code
    slot_usage:
      code:
        identifier: false
        key: true
slots:
  sku:
    range: string
    identifier: false
    key: true
  code:
    range: string
    identifier: true
";
    let ont = load_linkml(yaml).unwrap();
    let sku = ont
        .properties
        .iter()
        .find(|p| p.owner_class == "Part" && p.name == "sku")
        .unwrap();
    let code = ont
        .properties
        .iter()
        .find(|p| p.owner_class == "Part" && p.name == "code")
        .unwrap();

    assert!(
        sku.unique,
        "slot-level identifier: false with key: true must set unique"
    );
    assert!(
        code.unique,
        "slot_usage identifier: false with key: true must set unique"
    );
}

#[test]
fn manufacturing_and_lerobot_identifiers_preserved() {
    let mfg_yaml = include_str!("../../../../../examples/manufacturing.linkml.yaml");
    let mfg = load_linkml(mfg_yaml).unwrap();

    let is_id = |ont: &CanonicalOntology, cls: &str, prop: &str| {
        ont.properties
            .iter()
            .find(|p| p.owner_class == cls && p.name == prop)
            .unwrap_or_else(|| panic!("missing {cls}.{prop}"))
            .identifier
    };
    let is_unique = |ont: &CanonicalOntology, cls: &str, prop: &str| {
        ont.properties
            .iter()
            .find(|p| p.owner_class == cls && p.name == prop)
            .unwrap_or_else(|| panic!("missing {cls}.{prop}"))
            .unique
    };

    // Manufacturing: Supplier.name is declared identifier via class-level slot_usage.
    assert!(
        is_id(&mfg, "Supplier", "name"),
        "Supplier.name must be identifier"
    );
    assert!(
        is_unique(&mfg, "Supplier", "name"),
        "Supplier.name must stay unique"
    );
    assert!(
        is_id(&mfg, "Product", "sku"),
        "Product.sku must be identifier"
    );
    assert!(
        is_id(&mfg, "Part", "part_number"),
        "Part.part_number must be identifier"
    );
    assert!(
        is_id(&mfg, "Lot", "lot_id"),
        "Lot.lot_id must be identifier"
    );
    // Classes sharing the `name` slot without slot_usage must not be identifiers.
    assert!(
        !is_id(&mfg, "Product", "name"),
        "Product.name is not identifier"
    );
    assert!(!is_id(&mfg, "Part", "name"), "Part.name is not identifier");
    // Plant/Line declare  as identifier via slot_usage; DefectType via .
    assert!(is_id(&mfg, "Plant", "name"), "Plant.name must be identifier");
    assert!(is_id(&mfg, "Line", "name"), "Line.name must be identifier");
    assert!(
        is_id(&mfg, "DefectType", "code"),
        "DefectType.code must be identifier"
    );

    // LeRobot/priora lineage: slot-level `id` is identifier across classes.
    let lerobot_yaml =
        include_str!("../../../../../examples/llm/eval/fixtures/priora/lineage.linkml.yaml");
    let lerobot = load_linkml(lerobot_yaml).unwrap();
    assert!(
        is_id(&lerobot, "Robot", "id"),
        "Robot.id must be identifier"
    );
    assert!(
        is_unique(&lerobot, "Robot", "id"),
        "Robot.id must stay unique"
    );
    assert!(
        !is_id(&lerobot, "Robot", "label"),
        "Robot.label is not identifier"
    );
    assert!(
        is_id(&lerobot, "Dataset", "id"),
        "Dataset.id must be identifier"
    );
    assert!(
        !is_id(&lerobot, "Dataset", "label"),
        "Dataset.label is not identifier"
    );
}

#[test]
fn key_true_and_slot_usage_override_preserve_identifier() {
    let yaml = "\
id: https://example.org/ontographia/key-and-override
name: key-and-override
linkml_version: 1.7.0
classes:
  Part:
    slots:
      - part_number
      - serial
    slot_usage:
      serial:
        key: true
  DraftPart:
    slots:
      - part_number
    slot_usage:
      part_number:
        identifier: false
slots:
  part_number:
    range: string
    identifier: true
  serial:
    range: string
";
    let ont = load_linkml(yaml).unwrap();
    let find = |cls: &str, prop: &str| {
        ont.properties
            .iter()
            .find(|p| p.owner_class == cls && p.name == prop)
            .unwrap()
    };
    assert!(find("Part", "part_number").identifier);
    assert!(find("Part", "serial").identifier);
    assert!(!find("DraftPart", "part_number").identifier);

    // Verify JSON serialization exposes `identifier` distinctly from `unique`.
    let json = serde_json::to_value(&ont).unwrap();
    let props = json["properties"].as_array().unwrap();
    let part_serial = props
        .iter()
        .find(|p| p["owner_class"] == "Part" && p["name"] == "serial")
        .unwrap();
    assert_eq!(part_serial["identifier"], serde_json::json!(true));
    assert_eq!(part_serial["unique"], serde_json::json!(true));
}
