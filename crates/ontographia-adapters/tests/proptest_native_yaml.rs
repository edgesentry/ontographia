// Properties: native YAML ontology load is structurally closed, and loading
// never panics (issue #178).
//
// The seed, RNG algorithm, case budget, shrink budget and rejection limits are
// pinned in code, so PROPTEST_* environment variables cannot change a run, and
// every strategy states its size range. Failure persistence is off so a run
// never writes regression files. The shrink time cap only bounds CI time after
// a failure; it does not change which inputs are generated.

use ontographia_adapters::load_ontology;
use ontographia_adapters::native_yaml::NativeYamlAdapter;
use ontographia_adapters::registry::OntologyAdapter;
use ontographia_core::com::{CanonicalOntology, RelDirection};
use proptest::collection::vec;
use proptest::prelude::*;
use proptest::sample::select;
use proptest::test_runner::{Config, RngAlgorithm, RngSeed, TestCaseError, TestRunner};
use std::collections::HashSet;

const SEED: u64 = 178;
const CASES: u32 = 256;

fn config() -> Config {
    Config {
        cases: CASES,
        rng_algorithm: RngAlgorithm::ChaCha,
        rng_seed: RngSeed::Fixed(SEED),
        failure_persistence: None,
        max_shrink_iters: 1024,
        max_shrink_time: 10_000,
        max_local_rejects: 65_536,
        max_global_rejects: 1024,
        max_flat_map_regens: 1_000_000,
        max_default_size_range: 100,
        verbose: 0,
        ..Config::default()
    }
}

/// Run `test` on values drawn from `strategy` with the pinned `config()`.
///
/// This uses `TestRunner` directly instead of the `proptest!` macro: the macro
/// applies `PROPTEST_*` environment variables on top of the config it is
/// given, which would let `PROPTEST_CASES` or `PROPTEST_RNG_SEED` change a run.
fn check<S: Strategy>(strategy: S, test: impl Fn(S::Value) -> Result<(), TestCaseError>) {
    if let Err(failure) = TestRunner::new(config()).run(&strategy, test) {
        panic!("{failure}");
    }
}

/// A well-formed ontology, held as strings so a fault can be injected into any
/// field before it is rendered as YAML.
#[derive(Debug, Clone)]
struct Doc {
    classes: Vec<DocClass>,
    rels: Vec<DocRel>,
    props: Vec<DocProp>,
    extra_key: bool,
}

#[derive(Debug, Clone)]
struct DocClass {
    name: String,
    supers: Vec<String>,
    extra_key: bool,
}

#[derive(Debug, Clone)]
struct DocRel {
    name: String,
    from: Option<String>,
    to: Option<String>,
    direction: Option<String>,
    props: Vec<(String, bool)>,
    extra_key: bool,
}

#[derive(Debug, Clone)]
struct DocProp {
    name: String,
    owner: String,
    extra_key: bool,
}

impl Doc {
    /// Classes `Cls0..`, each with superclasses of a smaller index; every
    /// class owns at least one property; there is at least one relationship
    /// with both endpoints and one relationship property.
    fn from_picks(picks: &[u16]) -> Doc {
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
        let n = 2 + pick(4);
        let name = |i: usize| format!("Cls{i}");
        let classes = (0..n)
            .map(|i| DocClass {
                name: name(i),
                supers: if i == 0 || pick(2) == 0 {
                    vec![]
                } else {
                    vec![name(pick(i))]
                },
                extra_key: false,
            })
            .collect();
        let rels = (0..1 + pick(3))
            .map(|i| DocRel {
                name: format!("rel_{i}"),
                from: Some(name(pick(n))),
                to: (pick(5) != 0).then(|| name(pick(n))),
                direction: [None, Some("out"), Some("in"), Some("both")][pick(4)].map(String::from),
                props: (0..1 + pick(2)).map(|k| (format!("w{k}"), false)).collect(),
                extra_key: false,
            })
            .collect();
        let props = (0..n)
            .flat_map(|i| (0..1 + pick(2)).map(move |k| (i, k)))
            .map(|(i, k)| DocProp {
                name: format!("p{k}"),
                owner: name(i),
                extra_key: false,
            })
            .collect();
        Doc {
            classes,
            rels,
            props,
            extra_key: false,
        }
    }

    fn render(&self) -> String {
        let q = |s: &str| serde_json::to_string(s).expect("a string serialises");
        let mut out = String::new();
        if self.extra_key {
            out.push_str("bogus_key: 1\n");
        }
        out.push_str("classes:\n");
        for c in &self.classes {
            out.push_str(&format!("  - name: {}\n", q(&c.name)));
            if !c.supers.is_empty() {
                let supers: Vec<String> = c.supers.iter().map(|s| q(s)).collect();
                out.push_str(&format!("    super_classes: [{}]\n", supers.join(", ")));
            }
            if c.extra_key {
                out.push_str("    bogus_key: 1\n");
            }
        }
        out.push_str("relationships:\n");
        for r in &self.rels {
            out.push_str(&format!("  - name: {}\n", q(&r.name)));
            if let Some(from) = &r.from {
                out.push_str(&format!("    from_class: {}\n", q(from)));
            }
            if let Some(to) = &r.to {
                out.push_str(&format!("    to_class: {}\n", q(to)));
            }
            if let Some(direction) = &r.direction {
                out.push_str(&format!("    direction: {}\n", q(direction)));
            }
            if r.extra_key {
                out.push_str("    bogus_key: 1\n");
            }
            out.push_str("    properties:\n");
            for (name, extra_key) in &r.props {
                out.push_str(&format!("      - name: {}\n", q(name)));
                if *extra_key {
                    out.push_str("        bogus_key: 1\n");
                }
            }
        }
        out.push_str("properties:\n");
        for p in &self.props {
            out.push_str(&format!(
                "  - name: {}\n    owner_class: {}\n",
                q(&p.name),
                q(&p.owner)
            ));
            if p.extra_key {
                out.push_str("    bogus_key: 1\n");
            }
        }
        out
    }
}

fn load(yaml: &str) -> ontographia_core::Result<CanonicalOntology> {
    load_ontology(yaml.as_bytes(), Some("generated.native.yaml"))
}

fn expect_rejected(doc: &Doc, needle: &str) -> Result<(), TestCaseError> {
    let yaml = doc.render();
    match load(&yaml) {
        Ok(_) => Err(TestCaseError::fail(format!("accepted:\n{yaml}"))),
        Err(e) => {
            prop_assert!(
                e.to_string().contains(needle),
                "expected {needle:?} in {e}\n{yaml}"
            );
            Ok(())
        }
    }
}

fn arb_picks() -> impl Strategy<Value = Vec<u16>> {
    vec(any::<u16>(), 32..=96)
}

/// One structural fault per variant.
#[derive(Debug, Clone, Copy)]
enum Fault {
    UndeclaredFromClass,
    UndeclaredToClass,
    UndeclaredOwnerClass,
    UndeclaredSuperClass,
    DuplicateClass,
    DuplicateRelationship,
    DuplicateClassProperty,
    DuplicateRelationshipProperty,
    UnknownTopLevelKey,
    UnknownClassKey,
    UnknownRelationshipKey,
    UnknownRelationshipPropertyKey,
    UnknownPropertyKey,
}

const FAULTS: [Fault; 13] = [
    Fault::UndeclaredFromClass,
    Fault::UndeclaredToClass,
    Fault::UndeclaredOwnerClass,
    Fault::UndeclaredSuperClass,
    Fault::DuplicateClass,
    Fault::DuplicateRelationship,
    Fault::DuplicateClassProperty,
    Fault::DuplicateRelationshipProperty,
    Fault::UnknownTopLevelKey,
    Fault::UnknownClassKey,
    Fault::UnknownRelationshipKey,
    Fault::UnknownRelationshipPropertyKey,
    Fault::UnknownPropertyKey,
];

fn prop_well_formed_ontology_loads(picks: &[u16]) -> Result<(), TestCaseError> {
    let doc = Doc::from_picks(picks);
    let yaml = doc.render();
    let ont = load(&yaml).map_err(|e| TestCaseError::fail(format!("{e}\n{yaml}")))?;
    prop_assert_eq!(ont.classes.len(), doc.classes.len());
    prop_assert_eq!(ont.relationships.len(), doc.rels.len());
    prop_assert_eq!(ont.properties.len(), doc.props.len());
    for (loaded, rel) in ont.relationships.iter().zip(&doc.rels) {
        let want = match rel.direction.as_deref() {
            Some("in") => RelDirection::In,
            Some("both") => RelDirection::Both,
            _ => RelDirection::Out,
        };
        prop_assert_eq!(loaded.direction, want);
    }
    Ok(())
}

fn prop_single_fault_is_rejected(picks: &[u16], fault: Fault) -> Result<(), TestCaseError> {
    let mut doc = Doc::from_picks(picks);
    let at = usize::from(picks[0]);
    let needle = match fault {
        Fault::UndeclaredFromClass => {
            let i = at % doc.rels.len();
            doc.rels[i].from = Some("Ghost".into());
            "undeclared class 'Ghost' in from_class"
        }
        Fault::UndeclaredToClass => {
            let i = at % doc.rels.len();
            doc.rels[i].to = Some("Ghost".into());
            "undeclared class 'Ghost' in to_class"
        }
        Fault::UndeclaredOwnerClass => {
            let i = at % doc.props.len();
            doc.props[i].owner = "Ghost".into();
            "undeclared class 'Ghost' in owner_class"
        }
        Fault::UndeclaredSuperClass => {
            let i = at % doc.classes.len();
            doc.classes[i].supers.push("Ghost".into());
            "undeclared class 'Ghost' in super_classes"
        }
        Fault::DuplicateClass => {
            let again = doc.classes[at % doc.classes.len()].clone();
            doc.classes.push(again);
            "duplicate class name"
        }
        Fault::DuplicateRelationship => {
            let again = doc.rels[at % doc.rels.len()].clone();
            doc.rels.push(again);
            "duplicate relationship name"
        }
        Fault::DuplicateClassProperty => {
            let again = doc.props[at % doc.props.len()].clone();
            doc.props.push(again);
            "duplicate property"
        }
        Fault::DuplicateRelationshipProperty => {
            let i = at % doc.rels.len();
            let again = doc.rels[i].props[0].clone();
            doc.rels[i].props.push(again);
            "duplicate property"
        }
        Fault::UnknownTopLevelKey => {
            doc.extra_key = true;
            "unknown field `bogus_key`"
        }
        Fault::UnknownClassKey => {
            let i = at % doc.classes.len();
            doc.classes[i].extra_key = true;
            "unknown field `bogus_key`"
        }
        Fault::UnknownRelationshipKey => {
            let i = at % doc.rels.len();
            doc.rels[i].extra_key = true;
            "unknown field `bogus_key`"
        }
        Fault::UnknownRelationshipPropertyKey => {
            let i = at % doc.rels.len();
            doc.rels[i].props[0].1 = true;
            "unknown field `bogus_key`"
        }
        Fault::UnknownPropertyKey => {
            let i = at % doc.props.len();
            doc.props[i].extra_key = true;
            "unknown field `bogus_key`"
        }
    };
    expect_rejected(&doc, needle)
}

fn prop_invalid_direction_is_rejected(picks: &[u16], bad: &str) -> Result<(), TestCaseError> {
    let mut doc = Doc::from_picks(picks);
    let i = usize::from(picks[0]) % doc.rels.len();
    doc.rels[i].direction = Some(bad.to_string());
    expect_rejected(&doc, "unrecognised direction")
}

/// Whatever loads is structurally closed: every class reference resolves and
/// no name is duplicated.
fn assert_closed(ont: &CanonicalOntology) -> Result<(), TestCaseError> {
    let declared: HashSet<&str> = ont.classes.iter().map(|c| c.name.as_str()).collect();
    prop_assert_eq!(declared.len(), ont.classes.len());
    for c in &ont.classes {
        for s in &c.super_classes {
            prop_assert!(declared.contains(s.as_str()));
        }
    }
    let rels: HashSet<&str> = ont.relationships.iter().map(|r| r.name.as_str()).collect();
    prop_assert_eq!(rels.len(), ont.relationships.len());
    for r in &ont.relationships {
        for end in [&r.from_class, &r.to_class].into_iter().flatten() {
            prop_assert!(declared.contains(end.as_str()));
        }
    }
    let owned: HashSet<(&str, &str)> = ont
        .properties
        .iter()
        .map(|p| (p.owner_class.as_str(), p.name.as_str()))
        .collect();
    prop_assert_eq!(owned.len(), ont.properties.len());
    for p in &ont.properties {
        prop_assert!(declared.contains(p.owner_class.as_str()));
    }
    Ok(())
}

fn prop_damaged_yaml_never_panics(picks: &[u16], noise: &str) -> Result<(), TestCaseError> {
    let yaml = Doc::from_picks(picks).render();
    let cut = usize::from(picks[1]) % (yaml.len() + 1);
    let mut chars: Vec<char> = yaml.chars().collect();
    chars.truncate(cut.min(chars.len()));
    chars.extend(noise.chars());
    let damaged: String = chars.into_iter().collect();
    let _ = NativeYamlAdapter::parse(damaged.as_bytes());
    if let Ok(ont) = load(&damaged) {
        assert_closed(&ont)?;
    }
    Ok(())
}

#[test]
fn well_formed_ontology_loads() {
    check(arb_picks(), |picks| prop_well_formed_ontology_loads(&picks));
}

#[test]
fn single_structural_fault_is_rejected() {
    check((arb_picks(), select(FAULTS.to_vec())), |(picks, fault)| {
        prop_single_fault_is_rejected(&picks, fault)
    });
}

#[test]
fn unrecognised_direction_is_rejected() {
    let direction = prop_oneof![
        "[A-Za-z0-9_ -]{0,8}",
        select(vec![
            "OUT", "In", "BOTH", "outward", "", " out", "out ", "left", "null", "~"
        ])
        .prop_map(String::from),
    ]
    .prop_filter("a valid direction", |s| {
        !matches!(s.as_str(), "out" | "in" | "both")
    });
    check((arb_picks(), direction), |(picks, bad)| {
        prop_invalid_direction_is_rejected(&picks, &bad)
    });
}

#[test]
fn arbitrary_bytes_never_panic() {
    check(vec(any::<u8>(), 0..256), |bytes| {
        let _ = NativeYamlAdapter::parse(&bytes);
        if let Ok(ont) = load_ontology(&bytes, Some("any.native.yaml")) {
            assert_closed(&ont)?;
        }
        Ok(())
    });
}

#[test]
fn yaml_shaped_text_never_panics() {
    check("[a-z_:\\-\\[\\]{}'\"#&*!|>%@0-9 \n]{0,160}", |text| {
        let _ = NativeYamlAdapter::parse(text.as_bytes());
        if let Ok(ont) = load_ontology(text.as_bytes(), Some("any.native.yaml")) {
            assert_closed(&ont)?;
        }
        Ok(())
    });
}

#[test]
fn damaged_valid_yaml_never_panics() {
    check((arb_picks(), ".{0,24}"), |(picks, noise)| {
        prop_damaged_yaml_never_panics(&picks, &noise)
    });
}
