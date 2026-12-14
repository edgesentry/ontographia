mod proptest_common;

use ontographia_adapters::load_ontology;
use ontographia_adapters::registry::OntologyAdapter;
use ontographia_adapters::turtle_owl::TurtleOwlAdapter;
use proptest::collection::vec;
use proptest::prelude::*;
use proptest::sample::select;
use proptest_common::{
    assert_closed_and_consistent, assert_cyclic_terminates, assert_deterministic, check,
    truncate_and_corrupt,
};

const SEED: u64 = 21_604;

const XSD_IRIS: [&str; 5] = [
    "http://www.w3.org/2001/XMLSchema#string",
    "http://www.w3.org/2001/XMLSchema#integer",
    "http://www.w3.org/2001/XMLSchema#float",
    "http://www.w3.org/2001/XMLSchema#boolean",
    "http://www.w3.org/2001/XMLSchema#dateTime",
];

#[derive(Debug, Clone)]
struct OwlDoc {
    num_classes: usize,
    supers: Vec<Vec<usize>>,
    datatype_props: Vec<(usize, &'static str, bool)>, // (dom, xsd, untyped)
    object_props: Vec<(usize, usize, bool)>,          // (dom, rng, untyped)
}

impl OwlDoc {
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
            .map(|_| {
                (
                    pick(num_classes),
                    XSD_IRIS[pick(XSD_IRIS.len())],
                    pick(2) == 0,
                )
            })
            .collect();

        let extra_op = pick(2);
        let object_props = (0..(2 + extra_op))
            .map(|i| match i {
                0 => (0, 1, pick(2) == 0),
                1 => (1, 0, pick(2) == 0),
                _ => (pick(num_classes), pick(num_classes), pick(2) == 0),
            })
            .collect();

        Self {
            num_classes,
            supers,
            datatype_props,
            object_props,
        }
    }

    fn render(&self) -> String {
        let mut out = String::from(
            "@prefix ex: <http://example.org/ontographia/owl#> .\n\
             @prefix owl: <http://www.w3.org/2002/07/owl#> .\n\
             @prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> .\n\
             @prefix xsd: <http://www.w3.org/2001/XMLSchema#> .\n\n",
        );

        for c in 0..self.num_classes {
            out.push_str(&format!("ex:Cls{c} a owl:Class"));
            for sup in &self.supers[c] {
                out.push_str(&format!(" ;\n  rdfs:subClassOf ex:Cls{sup}"));
            }
            out.push_str(" .\n");
        }

        for (i, (dom, xsd, untyped)) in self.datatype_props.iter().enumerate() {
            if *untyped {
                out.push_str(&format!(
                    "ex:dp_{i} rdfs:domain ex:Cls{dom} ;\n  rdfs:range <{xsd}> .\n"
                ));
            } else {
                out.push_str(&format!(
                    "ex:dp_{i} a owl:DatatypeProperty ;\n  rdfs:domain ex:Cls{dom} ;\n  rdfs:range <{xsd}> .\n"
                ));
            }
        }

        for (i, (dom, rng, untyped)) in self.object_props.iter().enumerate() {
            if *untyped {
                out.push_str(&format!(
                    "ex:rel_{i} rdfs:domain ex:Cls{dom} ;\n  rdfs:range ex:Cls{rng} .\n"
                ));
            } else {
                out.push_str(&format!(
                    "ex:rel_{i} a owl:ObjectProperty ;\n  rdfs:domain ex:Cls{dom} ;\n  rdfs:range ex:Cls{rng} .\n"
                ));
            }
        }

        out
    }
}

fn arb_picks() -> impl Strategy<Value = Vec<u16>> {
    vec(any::<u16>(), 24..=64)
}

#[derive(Debug, Clone, Copy)]
enum OwlFault {
    UndeclaredRangeClass,
    UndeclaredDomainClass,
    UndeclaredSuperClass,
    SameLocalNameCollision,
}

#[test]
fn valid_turtle_owl_is_closed_and_deterministic() {
    check(SEED, arb_picks(), |picks| {
        let doc = OwlDoc::from_picks(&picks, false);
        let ttl = doc.render();
        let ont =
            assert_deterministic(ttl.as_bytes(), Some("gen.owl.ttl"), TurtleOwlAdapter::parse)?;
        assert_closed_and_consistent(&ont)?;
        assert_cyclic_terminates(&ont)?;
        prop_assert_eq!(ont.classes.len(), doc.num_classes);
        prop_assert_eq!(ont.relationships.len(), doc.object_props.len());
        prop_assert_eq!(ont.properties.len(), doc.datatype_props.len());
        Ok(())
    });
}

#[test]
fn cyclic_turtle_owl_inheritance_terminates_and_is_closed() {
    check(SEED + 1, arb_picks(), |picks| {
        let doc = OwlDoc::from_picks(&picks, true);
        let ttl = doc.render();
        let ont =
            assert_deterministic(ttl.as_bytes(), Some("cyc.owl.ttl"), TurtleOwlAdapter::parse)?;
        assert_closed_and_consistent(&ont)?;
        assert_cyclic_terminates(&ont)?;
        Ok(())
    });
}

#[test]
fn turtle_owl_structural_faults_return_errors() {
    let faults = select(vec![
        OwlFault::UndeclaredRangeClass,
        OwlFault::UndeclaredDomainClass,
        OwlFault::UndeclaredSuperClass,
        OwlFault::SameLocalNameCollision,
    ]);
    check(SEED + 2, (arb_picks(), faults), |(picks, fault)| {
        let mut ttl = OwlDoc::from_picks(&picks, false).render();
        match fault {
            OwlFault::UndeclaredRangeClass => {
                ttl.push_str(
                    "ex:bad_rel a owl:ObjectProperty ; rdfs:domain ex:Cls0 ; rdfs:range ex:Ghost .\n",
                );
            }
            OwlFault::UndeclaredDomainClass => {
                ttl.push_str(
                    "ex:bad_dp a owl:DatatypeProperty ; rdfs:domain ex:Ghost ; rdfs:range xsd:string .\n",
                );
            }
            OwlFault::UndeclaredSuperClass => {
                ttl.push_str("ex:Cls0 rdfs:subClassOf ex:Ghost .\n");
            }
            OwlFault::SameLocalNameCollision => {
                ttl.push_str("<http://other.example.org/ns#Cls0> a owl:Class .\n");
            }
        }
        let res = load_ontology(ttl.as_bytes(), Some("fault.owl.ttl"));
        prop_assert!(res.is_err(), "expected structured error for {fault:?}");
        Ok(())
    });
}

#[test]
fn turtle_owl_mutated_truncated_and_arbitrary_inputs_never_panic() {
    check(SEED + 3, (arb_picks(), ".{0,24}"), |(picks, noise)| {
        let ttl = OwlDoc::from_picks(&picks, false).render();
        let damaged = truncate_and_corrupt(&ttl, picks[0], &noise);
        let _ = TurtleOwlAdapter::parse(damaged.as_bytes());
        if let Ok(ont) = load_ontology(damaged.as_bytes(), Some("damaged.owl.ttl")) {
            assert_closed_and_consistent(&ont)?;
        }
        Ok(())
    });

    check(SEED + 4, vec(any::<u8>(), 0..256), |bytes| {
        let _ = TurtleOwlAdapter::parse(&bytes);
        if let Ok(ont) = load_ontology(&bytes, Some("arb.owl.ttl")) {
            assert_closed_and_consistent(&ont)?;
        }
        Ok(())
    });
}
