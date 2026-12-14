mod proptest_common;

use ontographia_adapters::linkml::LinkMlAdapter;
use ontographia_adapters::load_ontology;
use ontographia_adapters::registry::OntologyAdapter;
use ontographia_core::com::{CanonicalOntology, Datatype};
use proptest::collection::vec;
use proptest::prelude::*;
use proptest::sample::select;
use proptest::test_runner::TestCaseError;
use proptest_common::{
    assert_closed_and_consistent, assert_cyclic_terminates, assert_deterministic, check,
    truncate_and_corrupt,
};

const SEED: u64 = 21_601;

#[derive(Debug, Clone, Copy)]
enum RelPropForm {
    Shorthand,
    AnnotationObject,
    AnnotationList,
}

#[derive(Debug, Clone)]
struct LinkMlRelPropSpec {
    name: String,
    datatype_kw: &'static str,
    expected_datatype: Datatype,
    use_range_kw: bool,
    required: bool,
    iri: Option<String>,
    use_slot_uri_kw: bool,
}

#[derive(Debug, Clone)]
struct LinkMlRelSpec {
    slot_name: String,
    from_idx: usize,
    to_idx: usize,
    form: RelPropForm,
    props: Vec<LinkMlRelPropSpec>,
    usage_override: Option<LinkMlRelPropSpec>,
}

#[derive(Debug, Clone)]
struct LinkMlScalarSpec {
    slot_name: String,
    owner_indices: Vec<usize>,
    range_kw: &'static str,
    required: bool,
}

#[derive(Debug, Clone)]
struct LinkMlDoc {
    num_classes: usize,
    is_a: Vec<Option<usize>>,
    scalars: Vec<LinkMlScalarSpec>,
    rels: Vec<LinkMlRelSpec>,
}

const SCALAR_RANGES: [(&str, Datatype); 5] = [
    ("string", Datatype::String),
    ("integer", Datatype::Integer),
    ("float", Datatype::Float),
    ("boolean", Datatype::Boolean),
    ("datetime", Datatype::DateTime),
];

const REL_PROP_TYPES: [(&str, Datatype); 7] = [
    ("string", Datatype::String),
    ("int", Datatype::Integer),
    ("double", Datatype::Float),
    ("bool", Datatype::Boolean),
    ("date", Datatype::Date),
    ("date_time", Datatype::DateTime),
    ("iri", Datatype::Iri),
];

impl LinkMlDoc {
    fn from_picks(picks: &[u16], cyclic: bool) -> Self {
        let mut at = 0usize;
        let mut pick = |n: usize| {
            let raw = usize::from(picks[at % picks.len()]);
            at += 1;
            if n <= 1 {
                0
            } else {
                raw % n
            }
        };

        let num_classes = 2 + pick(4);
        let is_a = (0..num_classes)
            .map(|i| {
                if cyclic {
                    if num_classes >= 3 && i == 0 {
                        None
                    } else if num_classes >= 3 {
                        Some(if i + 1 >= num_classes { 1 } else { i + 1 })
                    } else {
                        Some((i + 1) % num_classes)
                    }
                } else if i == 0 || pick(2) == 0 {
                    None
                } else {
                    Some(pick(i))
                }
            })
            .collect();

        let num_scalars = 1 + pick(3);
        let scalars = (0..num_scalars)
            .map(|s| {
                let mut owners = vec![pick(num_classes)];
                if pick(2) == 0 {
                    let second = pick(num_classes);
                    if !owners.contains(&second) {
                        owners.push(second);
                    }
                }
                LinkMlScalarSpec {
                    slot_name: format!("prop_{s}"),
                    owner_indices: owners,
                    range_kw: SCALAR_RANGES[pick(SCALAR_RANGES.len())].0,
                    required: pick(2) == 1,
                }
            })
            .collect();

        // Always include at least two relationships (including a reciprocal pair
        // between Cls0 and Cls1) with relationship properties (#219).
        let extra_rels = pick(2);
        let mut rels = Vec::new();
        for r in 0..(2 + extra_rels) {
            let (from_idx, to_idx) = if r == 0 {
                (0, 1)
            } else if r == 1 {
                (1, 0)
            } else {
                (pick(num_classes), pick(num_classes))
            };
            let form = match pick(3) {
                0 => RelPropForm::Shorthand,
                1 => RelPropForm::AnnotationObject,
                _ => RelPropForm::AnnotationList,
            };
            let num_rp = 1 + pick(2);
            let props = (0..num_rp)
                .map(|p| {
                    let (kw, dt) = &REL_PROP_TYPES[pick(REL_PROP_TYPES.len())];
                    LinkMlRelPropSpec {
                        name: if p == 0 && r == 0 {
                            // Exercise literal "value" / "tag" key handling from #219.
                            ["value", "tag", "weight"][pick(3)].to_string()
                        } else {
                            format!("rp_{p}")
                        },
                        datatype_kw: kw,
                        expected_datatype: dt.clone(),
                        use_range_kw: pick(2) == 0,
                        required: pick(2) == 1,
                        iri: (pick(2) == 0).then(|| format!("ex:rp_{r}_{p}")),
                        use_slot_uri_kw: pick(2) == 0,
                    }
                })
                .collect();

            let usage_override = (pick(2) == 0).then(|| {
                let (kw, dt) = &REL_PROP_TYPES[pick(REL_PROP_TYPES.len())];
                LinkMlRelPropSpec {
                    name: "usage_note".to_string(),
                    datatype_kw: kw,
                    expected_datatype: dt.clone(),
                    use_range_kw: false,
                    required: pick(2) == 1,
                    iri: Some(format!("ex:usage_{r}")),
                    use_slot_uri_kw: false,
                }
            });

            rels.push(LinkMlRelSpec {
                slot_name: format!("rel_{r}"),
                from_idx,
                to_idx,
                form,
                props,
                usage_override,
            });
        }

        Self {
            num_classes,
            is_a,
            scalars,
            rels,
        }
    }

    fn render(&self) -> String {
        let mut out = String::from(
            "id: https://example.org/ontographia/proptest\n\
             name: proptest-linkml\n\
             linkml_version: 1.7.0\n\
             prefixes:\n\
               linkml: https://w3id.org/linkml/\n\
               ex: http://example.org/ontographia/proptest#\n\
             default_range: string\n\
             classes:\n",
        );

        for (c, parent) in self.is_a.iter().enumerate() {
            out.push_str(&format!("  Cls{c}:\n"));
            if let Some(parent) = parent {
                out.push_str(&format!("    is_a: Cls{parent}\n"));
            }
            let mut class_slots: Vec<String> = Vec::new();
            for s in &self.scalars {
                if s.owner_indices.contains(&c) {
                    class_slots.push(s.slot_name.clone());
                }
            }
            for r in &self.rels {
                if r.from_idx == c {
                    class_slots.push(r.slot_name.clone());
                }
            }
            if !class_slots.is_empty() {
                out.push_str("    slots:\n");
                for slot in &class_slots {
                    out.push_str(&format!("      - {slot}\n"));
                }
            }
            let usages: Vec<&LinkMlRelSpec> = self
                .rels
                .iter()
                .filter(|r| r.from_idx == c && r.usage_override.is_some())
                .collect();
            if !usages.is_empty() {
                out.push_str("    slot_usage:\n");
                for r in usages {
                    let u = r.usage_override.as_ref().unwrap();
                    out.push_str(&format!(
                        "      {}:\n        annotations:\n          relationship_properties:\n",
                        r.slot_name
                    ));
                    render_rel_prop(&mut out, "            ", u);
                }
            }
        }

        out.push_str("slots:\n");
        for s in &self.scalars {
            out.push_str(&format!(
                "  {}:\n    range: {}\n    required: {}\n",
                s.slot_name, s.range_kw, s.required
            ));
        }
        for r in &self.rels {
            out.push_str(&format!(
                "  {}:\n    range: Cls{}\n    annotations:\n",
                r.slot_name, r.to_idx
            ));
            match r.form {
                RelPropForm::Shorthand => {
                    out.push_str("      relationship_properties:\n");
                    for p in &r.props {
                        render_rel_prop(&mut out, "        ", p);
                    }
                }
                RelPropForm::AnnotationObject => {
                    out.push_str(
                        "      relationship_properties:\n        tag: relationship_properties\n        value:\n",
                    );
                    for p in &r.props {
                        render_rel_prop(&mut out, "          ", p);
                    }
                }
                RelPropForm::AnnotationList => {
                    let idx = out.rfind("    annotations:\n").unwrap();
                    out.truncate(idx);
                    out.push_str(
                        "    annotations:\n      - tag: relationship_properties\n        value:\n",
                    );
                    for p in &r.props {
                        render_rel_prop(&mut out, "          ", p);
                    }
                }
            }
        }
        out
    }
}

fn render_rel_prop(out: &mut String, indent: &str, p: &LinkMlRelPropSpec) {
    out.push_str(&format!("{indent}{}:\n", p.name));
    let key = if p.use_range_kw { "range" } else { "datatype" };
    out.push_str(&format!("{indent}  {key}: {}\n", p.datatype_kw));
    out.push_str(&format!("{indent}  required: {}\n", p.required));
    if let Some(iri) = &p.iri {
        let iri_key = if p.use_slot_uri_kw { "slot_uri" } else { "iri" };
        out.push_str(&format!("{indent}  {iri_key}: {iri}\n"));
    }
}

fn arb_picks() -> impl Strategy<Value = Vec<u16>> {
    vec(any::<u16>(), 32..=96)
}

#[derive(Debug, Clone, Copy)]
enum LinkMlFault {
    RelPropsOnScalarSlot,
    ConflictingRangeAndDatatype,
    ConflictingSlotUriAndIri,
    UnknownRelPropField,
    DuplicateClass,
}

const FAULTS: [LinkMlFault; 5] = [
    LinkMlFault::RelPropsOnScalarSlot,
    LinkMlFault::ConflictingRangeAndDatatype,
    LinkMlFault::ConflictingSlotUriAndIri,
    LinkMlFault::UnknownRelPropField,
    LinkMlFault::DuplicateClass,
];

fn assert_matches_doc(
    ont: &CanonicalOntology,
    doc: &LinkMlDoc,
) -> std::result::Result<(), TestCaseError> {
    prop_assert_eq!(ont.classes.len(), doc.num_classes);
    for (c, parent) in doc.is_a.iter().enumerate() {
        let cname = format!("Cls{c}");
        let loaded = ont
            .resolve_class(&cname)
            .ok_or_else(|| TestCaseError::fail(format!("missing class {cname}")))?;
        let expected_supers: Vec<String> =
            parent.map(|p| vec![format!("Cls{p}")]).unwrap_or_default();
        prop_assert_eq!(
            &loaded.super_classes,
            &expected_supers,
            "super_classes mismatch for {}",
            cname
        );
    }

    prop_assert_eq!(ont.relationships.len(), doc.rels.len());
    for r in &doc.rels {
        let loaded = ont
            .resolve_relationship(&r.slot_name)
            .ok_or_else(|| TestCaseError::fail(format!("missing rel {}", r.slot_name)))?;
        let expected_from = format!("Cls{}", r.from_idx);
        let expected_to = format!("Cls{}", r.to_idx);
        prop_assert_eq!(
            loaded.from_class.as_deref(),
            Some(expected_from.as_str()),
            "from_class mismatch for {}",
            r.slot_name
        );
        prop_assert_eq!(
            loaded.to_class.as_deref(),
            Some(expected_to.as_str()),
            "to_class mismatch for {}",
            r.slot_name
        );
        for p in &r.props {
            let rp = loaded
                .properties
                .iter()
                .find(|x| x.name == p.name)
                .ok_or_else(|| {
                    TestCaseError::fail(format!("missing rel prop {}.{}", r.slot_name, p.name))
                })?;
            prop_assert_eq!(&rp.datatype, &p.expected_datatype);
            prop_assert_eq!(rp.required, p.required);
            prop_assert_eq!(&rp.iri, &p.iri);
        }
        if let Some(u) = &r.usage_override {
            let rp = loaded
                .properties
                .iter()
                .find(|x| x.name == u.name)
                .ok_or_else(|| {
                    TestCaseError::fail(format!(
                        "missing usage rel prop {}.{}",
                        r.slot_name, u.name
                    ))
                })?;
            prop_assert_eq!(&rp.datatype, &u.expected_datatype);
        }
    }
    Ok(())
}

#[test]
fn valid_linkml_with_rel_props_is_closed_and_deterministic() {
    check(SEED, arb_picks(), |picks| {
        let doc = LinkMlDoc::from_picks(&picks, false);
        let yaml = doc.render();
        let ont = assert_deterministic(
            yaml.as_bytes(),
            Some("gen.linkml.yaml"),
            LinkMlAdapter::parse,
        )?;
        assert_closed_and_consistent(&ont)?;
        assert_cyclic_terminates(&ont)?;
        assert_matches_doc(&ont, &doc)?;
        Ok(())
    });
}

#[test]
fn cyclic_linkml_inheritance_terminates_and_is_closed() {
    check(SEED + 1, arb_picks(), |picks| {
        let doc = LinkMlDoc::from_picks(&picks, true);
        let yaml = doc.render();
        let ont = assert_deterministic(
            yaml.as_bytes(),
            Some("cyc.linkml.yaml"),
            LinkMlAdapter::parse,
        )?;
        assert_closed_and_consistent(&ont)?;
        assert_cyclic_terminates(&ont)?;
        assert_matches_doc(&ont, &doc)?;
        Ok(())
    });
}

#[test]
fn linkml_structural_faults_return_errors_without_panic() {
    check(
        SEED + 2,
        (arb_picks(), select(FAULTS.to_vec())),
        |(picks, fault)| {
            let doc = LinkMlDoc::from_picks(&picks, false);
            let mut yaml = doc.render();
            match fault {
                LinkMlFault::RelPropsOnScalarSlot => {
                    yaml.push_str(
                        "  bad_scalar:\n    range: string\n    annotations:\n      relationship_properties:\n        w:\n          datatype: string\n",
                    );
                }
                LinkMlFault::ConflictingRangeAndDatatype => {
                    yaml.push_str(
                        "  bad_conflict:\n    range: Cls0\n    annotations:\n      relationship_properties:\n        w:\n          range: string\n          datatype: string\n",
                    );
                }
                LinkMlFault::ConflictingSlotUriAndIri => {
                    yaml.push_str(
                        "  bad_iri:\n    range: Cls0\n    annotations:\n      relationship_properties:\n        w:\n          datatype: string\n          slot_uri: ex:a\n          iri: ex:b\n",
                    );
                }
                LinkMlFault::UnknownRelPropField => {
                    yaml.push_str(
                        "  bad_field:\n    range: Cls0\n    annotations:\n      relationship_properties:\n        w:\n          datatype: string\n          bogus: 1\n",
                    );
                }
                LinkMlFault::DuplicateClass => {
                    let needle = "classes:\n";
                    let pos = yaml.find(needle).unwrap() + needle.len();
                    yaml.insert_str(
                        pos,
                        "  DupCls:\n    description: a\n  DupCls:\n    description: b\n",
                    );
                }
            }
            let res = load_ontology(yaml.as_bytes(), Some("fault.linkml.yaml"));
            prop_assert!(res.is_err(), "expected structured error for {fault:?}");
            Ok(())
        },
    );
}

#[test]
fn linkml_mutated_truncated_and_arbitrary_inputs_never_panic() {
    check(SEED + 3, (arb_picks(), ".{0,24}"), |(picks, noise)| {
        let yaml = LinkMlDoc::from_picks(&picks, false).render();
        let damaged = truncate_and_corrupt(&yaml, picks[0], &noise);
        let _ = LinkMlAdapter::parse(damaged.as_bytes());
        if let Ok(ont) = load_ontology(damaged.as_bytes(), Some("damaged.linkml.yaml")) {
            assert_closed_and_consistent(&ont)?;
        }
        Ok(())
    });

    check(SEED + 4, vec(any::<u8>(), 0..256), |bytes| {
        let _ = LinkMlAdapter::parse(&bytes);
        if let Ok(ont) = load_ontology(&bytes, Some("arb.linkml.yaml")) {
            assert_closed_and_consistent(&ont)?;
        }
        Ok(())
    });
}
