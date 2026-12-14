mod proptest_common;

use ontographia_adapters::load_ontology;
use ontographia_adapters::registry::OntologyAdapter;
use ontographia_adapters::shacl::ShaclAdapter;
use ontographia_core::com::Datatype;
use proptest::collection::vec;
use proptest::prelude::*;
use proptest::sample::select;
use proptest_common::{
    assert_closed_and_consistent, assert_cyclic_terminates, assert_deterministic, check,
    truncate_and_corrupt,
};

const SEED: u64 = 21_602;

const XSD_TYPES: [(&str, Datatype); 5] = [
    ("http://www.w3.org/2001/XMLSchema#string", Datatype::String),
    (
        "http://www.w3.org/2001/XMLSchema#integer",
        Datatype::Integer,
    ),
    ("http://www.w3.org/2001/XMLSchema#float", Datatype::Float),
    (
        "http://www.w3.org/2001/XMLSchema#boolean",
        Datatype::Boolean,
    ),
    (
        "http://www.w3.org/2001/XMLSchema#dateTime",
        Datatype::DateTime,
    ),
];

#[derive(Debug, Clone)]
struct ShaclDoc {
    num_classes: usize,
    supers: Vec<Vec<usize>>,
    datatype_props: Vec<(usize, &'static str)>,
    object_props: Vec<(usize, usize)>,
    patterns: Vec<(usize, String)>,
}

impl ShaclDoc {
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
        let supers = (0..num_classes)
            .map(|c| {
                if cyclic {
                    if num_classes >= 3 && c == 0 {
                        vec![]
                    } else if num_classes >= 3 {
                        vec![if c + 1 >= num_classes { 1 } else { c + 1 }]
                    } else {
                        vec![(c + 1) % num_classes]
                    }
                } else if c == 0 {
                    vec![]
                } else {
                    let count = pick(c.min(2) + 1);
                    let mut s = Vec::new();
                    for _ in 0..count {
                        let p = pick(c);
                        if !s.contains(&p) {
                            s.push(p);
                        }
                    }
                    s
                }
            })
            .collect();

        let num_dp = 1 + pick(3);
        let datatype_props = (0..num_dp)
            .map(|_| (pick(num_classes), XSD_TYPES[pick(XSD_TYPES.len())].0))
            .collect();

        let extra_op = pick(2);
        let object_props = (0..(2 + extra_op))
            .map(|i| match i {
                0 => (0, 1),
                1 => (1, 0),
                _ => (pick(num_classes), pick(num_classes)),
            })
            .collect();

        let patterns = (0..num_dp)
            .map(|i| (i, format!("^[A-Za-z]{{1,{}}}$", 2 + pick(5))))
            .collect();

        Self {
            num_classes,
            supers,
            datatype_props,
            object_props,
            patterns,
        }
    }

    fn render(&self) -> String {
        let mut out = String::from(
            "@prefix ex: <http://example.org/ontographia/shacl#> .\n\
             @prefix owl: <http://www.w3.org/2002/07/owl#> .\n\
             @prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> .\n\
             @prefix sh: <http://www.w3.org/ns/shacl#> .\n\
             @prefix xsd: <http://www.w3.org/2001/XMLSchema#> .\n\n",
        );

        for c in 0..self.num_classes {
            out.push_str(&format!("ex:Cls{c} a owl:Class"));
            for sup in &self.supers[c] {
                out.push_str(&format!(" ;\n  rdfs:subClassOf ex:Cls{sup}"));
            }
            out.push_str(" .\n");
        }

        for (i, (dom, xsd)) in self.datatype_props.iter().enumerate() {
            out.push_str(&format!(
                "ex:dp_{i} a owl:DatatypeProperty ;\n  rdfs:domain ex:Cls{dom} ;\n  rdfs:range <{xsd}> .\n"
            ));
        }

        for (i, (dom, rng)) in self.object_props.iter().enumerate() {
            out.push_str(&format!(
                "ex:rel_{i} a owl:ObjectProperty ;\n  rdfs:domain ex:Cls{dom} ;\n  rdfs:range ex:Cls{rng} .\n"
            ));
        }

        for (i, (dom, xsd)) in self.datatype_props.iter().enumerate() {
            let pat = &self.patterns[i].1;
            out.push_str(&format!(
                "_:shape_{i} a sh:NodeShape ;\n  sh:targetClass ex:Cls{dom} ;\n  sh:property [\n    sh:path ex:dp_{i} ; sh:datatype <{xsd}> ; sh:pattern \"{pat}\"\n  ] .\n"
            ));
        }

        out
    }
}

fn arb_picks() -> impl Strategy<Value = Vec<u16>> {
    vec(any::<u16>(), 24..=64)
}

#[derive(Debug, Clone, Copy)]
enum ShaclFault {
    Range,
    Domain,
    Super,
}

#[test]
fn valid_shacl_is_closed_and_deterministic() {
    check(SEED, arb_picks(), |picks| {
        let doc = ShaclDoc::from_picks(&picks, false);
        let ttl = doc.render();
        let ont = assert_deterministic(ttl.as_bytes(), Some("gen.shacl.ttl"), ShaclAdapter::parse)?;
        assert_closed_and_consistent(&ont)?;
        assert_cyclic_terminates(&ont)?;
        prop_assert_eq!(ont.classes.len(), doc.num_classes);
        prop_assert_eq!(ont.relationships.len(), doc.object_props.len());
        prop_assert!(!ont.constraints.is_empty());
        Ok(())
    });
}

#[test]
fn cyclic_shacl_inheritance_terminates_and_is_closed() {
    check(SEED + 1, arb_picks(), |picks| {
        let doc = ShaclDoc::from_picks(&picks, true);
        let ttl = doc.render();
        let ont = assert_deterministic(ttl.as_bytes(), Some("cyc.shacl.ttl"), ShaclAdapter::parse)?;
        assert_closed_and_consistent(&ont)?;
        assert_cyclic_terminates(&ont)?;
        Ok(())
    });
}

#[test]
fn shacl_structural_faults_return_errors() {
    let faults = select(vec![
        ShaclFault::Range,
        ShaclFault::Domain,
        ShaclFault::Super,
    ]);
    check(SEED + 2, (arb_picks(), faults), |(picks, fault)| {
        let mut ttl = ShaclDoc::from_picks(&picks, false).render();
        match fault {
            ShaclFault::Range => {
                ttl.push_str(
                    "ex:bad_rel a owl:ObjectProperty ; rdfs:domain ex:Cls0 ; rdfs:range ex:Ghost .\n",
                );
            }
            ShaclFault::Domain => {
                ttl.push_str(
                    "ex:bad_dp a owl:DatatypeProperty ; rdfs:domain ex:Ghost ; rdfs:range xsd:string .\n",
                );
            }
            ShaclFault::Super => {
                ttl.push_str("ex:Cls0 rdfs:subClassOf ex:Ghost .\n");
            }
        }
        let res = load_ontology(ttl.as_bytes(), Some("fault.shacl.ttl"));
        prop_assert!(res.is_err(), "expected structured error for {fault:?}");
        Ok(())
    });
}

#[test]
fn shacl_mutated_truncated_and_arbitrary_inputs_never_panic() {
    check(SEED + 3, (arb_picks(), ".{0,24}"), |(picks, noise)| {
        let ttl = ShaclDoc::from_picks(&picks, false).render();
        let damaged = truncate_and_corrupt(&ttl, picks[0], &noise);
        let _ = ShaclAdapter::parse(damaged.as_bytes());
        if let Ok(ont) = load_ontology(damaged.as_bytes(), Some("damaged.shacl.ttl")) {
            assert_closed_and_consistent(&ont)?;
        }
        Ok(())
    });

    check(SEED + 4, vec(any::<u8>(), 0..256), |bytes| {
        let _ = ShaclAdapter::parse(&bytes);
        if let Ok(ont) = load_ontology(&bytes, Some("arb.shacl.ttl")) {
            assert_closed_and_consistent(&ont)?;
        }
        Ok(())
    });
}
