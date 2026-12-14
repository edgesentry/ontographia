mod proptest_common;

use ontographia_adapters::load_ontology;
use ontographia_adapters::registry::OntologyAdapter;
use ontographia_adapters::samm::SammAdapter;
use ontographia_core::com::CanonicalOntology;
use proptest::collection::vec;
use proptest::prelude::*;
use proptest::sample::select;
use proptest::test_runner::TestCaseError;
use proptest_common::{
    assert_closed_and_consistent, assert_cyclic_terminates, assert_deterministic, check,
    truncate_and_corrupt,
};

const SEED: u64 = 21_603;

const SAMM_PREFIXES: &str = "\
@prefix : <urn:samm:org.example.proptest:1.0.0#> .
@prefix samm: <urn:samm:org.eclipse.esmf.samm:meta-model:2.1.0#> .
@prefix samm-c: <urn:samm:org.eclipse.esmf.samm:characteristic:2.1.0#> .
@prefix xsd: <http://www.w3.org/2001/XMLSchema#> .
@prefix rdf: <http://www.w3.org/1999/02/22-rdf-syntax-ns#> .
";

#[derive(Debug, Clone)]
struct SammDoc {
    num_entities: usize,
    scalar_props: Vec<(usize, bool, bool)>, // (owner_idx, optional, is_enum)
    entity_rels: Vec<(usize, usize, bool)>, // (from_idx, to_idx, shared_with_aspect)
}

impl SammDoc {
    fn from_picks(picks: &[u16], cyclic_rels: bool) -> Self {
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

        let num_entities = 2 + pick(3); // Entity1..EntityK, plus Aspect0 (total 3..5 classes)
        let total_classes = 1 + num_entities;

        let num_scalars = 1 + pick(3);
        let scalar_props = (0..num_scalars)
            .map(|i| (pick(total_classes), pick(2) == 1, i == 0 && pick(2) == 0))
            .collect();

        let mut entity_rels = Vec::new();
        if cyclic_rels {
            // Cyclic entity-to-entity references: Entity1 -> Entity2 -> Entity1
            entity_rels.push((0, 1, false));
            entity_rels.push((1, 2, false));
            entity_rels.push((2, 1, false));
        } else {
            entity_rels.push((0, 1, pick(2) == 0));
            entity_rels.push((1, 0, false));
            if pick(2) == 0 {
                entity_rels.push((pick(total_classes), 1 + pick(num_entities), false));
            }
        }

        Self {
            num_entities,
            scalar_props,
            entity_rels,
        }
    }

    fn class_name(idx: usize) -> String {
        if idx == 0 {
            "Aspect0".to_string()
        } else {
            format!("Entity{idx}")
        }
    }

    fn render(&self) -> String {
        let mut out = String::from(SAMM_PREFIXES);
        out.push('\n');

        let total_classes = 1 + self.num_entities;
        let mut class_props: Vec<Vec<(String, bool)>> = vec![Vec::new(); total_classes];

        for (i, (owner, optional, is_enum)) in self.scalar_props.iter().enumerate() {
            let pname = format!("sp_{i}");
            class_props[*owner].push((pname.clone(), *optional));
            if *is_enum {
                out.push_str(&format!(
                    ":{pname} a samm:Property ;\n  samm:characteristic :EnumChar_{i} .\n\
                     :EnumChar_{i} a samm-c:Enumeration ;\n  samm:dataType xsd:string ;\n  samm-c:values ( \"A\" \"B\" ) .\n"
                ));
            } else {
                let char_iri = match i % 3 {
                    0 => "samm-c:Text",
                    1 => "samm-c:Boolean",
                    _ => "samm-c:Timestamp",
                };
                out.push_str(&format!(
                    ":{pname} a samm:Property ;\n  samm:characteristic {char_iri} .\n"
                ));
            }
        }

        for (i, (from_idx, to_idx, shared)) in self.entity_rels.iter().enumerate() {
            let pname = format!("ep_{i}");
            let target = Self::class_name(*to_idx);
            class_props[*from_idx].push((pname.clone(), false));
            if *shared && *from_idx != 0 {
                class_props[0].push((pname.clone(), false));
            }
            out.push_str(&format!(
                ":{pname} a samm:Property ;\n  samm:characteristic :RelChar_{i} .\n\
                 :RelChar_{i} a samm-c:SingleEntity ;\n  samm:dataType :{target} .\n"
            ));
        }

        for (c_idx, props) in class_props.iter().enumerate() {
            let cname = Self::class_name(c_idx);
            let kind = if c_idx == 0 {
                "samm:Aspect"
            } else {
                "samm:Entity"
            };
            out.push_str(&format!(":{cname} a {kind}"));
            if !props.is_empty() {
                out.push_str(" ;\n  samm:properties (");
                for (pname, optional) in props {
                    if *optional {
                        out.push_str(&format!(" [ samm:property :{pname} ; samm:optional true ]"));
                    } else {
                        out.push_str(&format!(" :{pname}"));
                    }
                }
                out.push_str(" )");
            }
            out.push_str(" .\n");
        }

        out
    }
}

fn arb_picks() -> impl Strategy<Value = Vec<u16>> {
    vec(any::<u16>(), 24..=64)
}

#[derive(Debug, Clone, Copy)]
enum SammCycleFault {
    ElementCharacteristicCycle,
    RdfCollectionCycle,
}

#[derive(Debug, Clone, Copy)]
enum SammValidationFault {
    UndeclaredEntityTarget,
    AbstractEntity,
    DefaultValue,
    MissingCharacteristic,
}

fn assert_matches_doc(
    ont: &CanonicalOntology,
    doc: &SammDoc,
) -> std::result::Result<(), TestCaseError> {
    prop_assert_eq!(ont.classes.len(), 1 + doc.num_entities);

    let mut expected_rels: Vec<(String, String, String)> = Vec::new();
    for (i, (from_idx, to_idx, shared)) in doc.entity_rels.iter().enumerate() {
        let from_name = SammDoc::class_name(*from_idx);
        let to_name = SammDoc::class_name(*to_idx);
        if *shared && *from_idx != 0 {
            expected_rels.push((
                format!("ep_{i}_{from_name}"),
                from_name.clone(),
                to_name.clone(),
            ));
            expected_rels.push((format!("ep_{i}_Aspect0"), "Aspect0".to_string(), to_name));
        } else {
            expected_rels.push((format!("ep_{i}"), from_name, to_name));
        }
    }

    prop_assert_eq!(ont.relationships.len(), expected_rels.len());
    for (rname, expected_from, expected_to) in expected_rels {
        let loaded = ont
            .resolve_relationship(&rname)
            .ok_or_else(|| TestCaseError::fail(format!("missing rel {rname}")))?;
        prop_assert_eq!(
            loaded.from_class.as_deref(),
            Some(expected_from.as_str()),
            "from_class mismatch for {}",
            rname
        );
        prop_assert_eq!(
            loaded.to_class.as_deref(),
            Some(expected_to.as_str()),
            "to_class mismatch for {}",
            rname
        );
    }

    prop_assert_eq!(ont.properties.len(), doc.scalar_props.len());
    for (i, (owner_idx, optional, _)) in doc.scalar_props.iter().enumerate() {
        let pname = format!("sp_{i}");
        let expected_owner = SammDoc::class_name(*owner_idx);
        let loaded = ont
            .properties
            .iter()
            .find(|p| p.name == pname)
            .ok_or_else(|| TestCaseError::fail(format!("missing property {pname}")))?;
        prop_assert_eq!(
            &loaded.owner_class,
            &expected_owner,
            "owner_class mismatch for {}",
            pname
        );
        prop_assert_eq!(
            loaded.required,
            !*optional,
            "required mismatch for {}",
            pname
        );
    }

    Ok(())
}

#[test]
fn valid_samm_is_closed_and_deterministic() {
    check(SEED, arb_picks(), |picks| {
        let doc = SammDoc::from_picks(&picks, false);
        let ttl = doc.render();
        let ont = assert_deterministic(ttl.as_bytes(), Some("gen.ttl"), SammAdapter::parse)?;
        assert_closed_and_consistent(&ont)?;
        assert_cyclic_terminates(&ont)?;
        assert_matches_doc(&ont, &doc)?;
        Ok(())
    });
}

#[test]
fn cyclic_samm_models_terminate_safely() {
    // Valid cyclic entity-to-entity relationships load cleanly and terminate.
    check(SEED + 1, arb_picks(), |picks| {
        let doc = SammDoc::from_picks(&picks, true);
        let ttl = doc.render();
        let ont = assert_deterministic(ttl.as_bytes(), Some("cyc.ttl"), SammAdapter::parse)?;
        assert_closed_and_consistent(&ont)?;
        assert_cyclic_terminates(&ont)?;
        assert_matches_doc(&ont, &doc)?;
        Ok(())
    });

    // Invalid characteristic / RDF collection cycles terminate with structured Err.
    let cycle_faults = select(vec![
        SammCycleFault::ElementCharacteristicCycle,
        SammCycleFault::RdfCollectionCycle,
    ]);
    check(SEED + 2, cycle_faults, |fault| {
        let ttl = match fault {
            SammCycleFault::ElementCharacteristicCycle => format!(
                "{SAMM_PREFIXES}\n\
                 :Aspect0 a samm:Aspect ; samm:properties ( :p0 ) .\n\
                 :p0 a samm:Property ; samm:characteristic :C0 .\n\
                 :C0 a samm-c:Collection ; samm-c:elementCharacteristic :C1 .\n\
                 :C1 a samm-c:List ; samm-c:elementCharacteristic :C0 .\n"
            ),
            SammCycleFault::RdfCollectionCycle => format!(
                "{SAMM_PREFIXES}\n\
                 :Aspect0 a samm:Aspect ; samm:properties _:n0 .\n\
                 :p0 a samm:Property ; samm:characteristic samm-c:Text .\n\
                 _:n0 rdf:first :p0 ; rdf:rest _:n1 .\n\
                 _:n1 rdf:first :p0 ; rdf:rest _:n0 .\n"
            ),
        };
        let res = load_ontology(ttl.as_bytes(), Some("cycle_fault.ttl"));
        prop_assert!(res.is_err(), "expected structured error for {fault:?}");
        Ok(())
    });
}

#[test]
fn samm_structural_faults_return_errors() {
    let faults = select(vec![
        SammValidationFault::UndeclaredEntityTarget,
        SammValidationFault::AbstractEntity,
        SammValidationFault::DefaultValue,
        SammValidationFault::MissingCharacteristic,
    ]);
    check(SEED + 3, (arb_picks(), faults), |(picks, fault)| {
        let mut ttl = SammDoc::from_picks(&picks, false).render();
        match fault {
            SammValidationFault::UndeclaredEntityTarget => {
                ttl.push_str(
                    ":bad_ep a samm:Property ; samm:characteristic :BadRel .\n\
                     :BadRel a samm-c:SingleEntity ; samm:dataType :GhostEntity .\n",
                );
            }
            SammValidationFault::AbstractEntity => {
                ttl.push_str(":Abs a samm:AbstractEntity .\n");
            }
            SammValidationFault::DefaultValue => {
                ttl.push_str(
                    ":bad_def a samm:Property ; samm:characteristic :BadState .\n\
                     :BadState a samm-c:State ; samm:dataType xsd:string ; samm-c:values ( \"X\" ) ; samm-c:defaultValue \"X\" .\n",
                );
            }
            SammValidationFault::MissingCharacteristic => {
                ttl.push_str(":bad_prop a samm:Property .\n");
            }
        }
        let res = load_ontology(ttl.as_bytes(), Some("fault.ttl"));
        prop_assert!(res.is_err(), "expected structured error for {fault:?}");
        Ok(())
    });
}

#[test]
fn samm_mutated_truncated_and_arbitrary_inputs_never_panic() {
    check(SEED + 4, (arb_picks(), ".{0,24}"), |(picks, noise)| {
        let ttl = SammDoc::from_picks(&picks, false).render();
        let damaged = truncate_and_corrupt(&ttl, picks[0], &noise);
        let _ = SammAdapter::parse(damaged.as_bytes());
        if let Ok(ont) = load_ontology(damaged.as_bytes(), Some("damaged.ttl")) {
            assert_closed_and_consistent(&ont)?;
        }
        Ok(())
    });

    check(SEED + 5, vec(any::<u8>(), 0..256), |bytes| {
        let _ = SammAdapter::parse(&bytes);
        if let Ok(ont) = load_ontology(&bytes, Some("arb.ttl")) {
            assert_closed_and_consistent(&ont)?;
        }
        Ok(())
    });
}
