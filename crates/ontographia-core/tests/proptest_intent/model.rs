// A small test-side description of an ontology, an independent oracle for
// which hops are legal, and a builder that turns picks into a valid Intent.

use ontographia_core::com::{
    CanonicalOntology, ClassDef, Datatype, PropertyDef, RelDef, RelDirection,
};
use ontographia_core::intent::{
    AggregateFn, Direction, FilterExpr, FilterOp, Intent, NodeRef, OrderBy, ReturnItem, SubPattern,
    TraverseStep,
};
use serde_json::Value;

use crate::support::Picker;

pub const DIRECTIONS: [Direction; 3] = [Direction::Out, Direction::In, Direction::Both];

const OPS: [FilterOp; 8] = [
    FilterOp::Eq,
    FilterOp::Neq,
    FilterOp::Lt,
    FilterOp::Lte,
    FilterOp::Gt,
    FilterOp::Gte,
    FilterOp::In,
    FilterOp::Contains,
];

pub fn class_name(i: usize) -> String {
    format!("Cls{i}")
}

pub fn rel_name(i: usize) -> String {
    format!("rel_{i}")
}

/// A relationship's declared endpoints; `None` means unconstrained.
#[derive(Debug, Clone)]
pub struct ModelRel {
    pub from: Option<usize>,
    pub to: Option<usize>,
}

/// Classes are indexed `0..n`; a class only has superclasses with a smaller
/// index, so the hierarchy is acyclic. Relationship 0 always runs from class 0
/// to class 1, and class 0 always owns the property `name0`.
#[derive(Debug, Clone)]
pub struct Model {
    pub supers: Vec<Vec<usize>>,
    pub rels: Vec<ModelRel>,
    pub props: Vec<(usize, String)>,
}

impl Model {
    pub fn from_picker(p: &mut Picker) -> Model {
        let n = 2 + p.pick(4);
        let mut supers = vec![vec![]];
        for i in 1..n {
            let mut parents = Vec::new();
            for _ in 0..p.pick(3) {
                let parent = p.pick(i);
                if !parents.contains(&parent) {
                    parents.push(parent);
                }
            }
            supers.push(parents);
        }

        let mut rels = vec![ModelRel {
            from: Some(0),
            to: Some(1),
        }];
        for _ in 0..p.pick(4) {
            let from = if p.pick(8) == 0 {
                None
            } else {
                Some(p.pick(n))
            };
            let to = if p.pick(8) == 0 {
                None
            } else {
                Some(p.pick(n))
            };
            rels.push(ModelRel { from, to });
        }

        let mut props = vec![(0, "name0".to_string())];
        for _ in 0..p.pick(6) {
            let owner = p.pick(n);
            let name = format!("p{}", p.pick(3));
            if !props.contains(&(owner, name.clone())) {
                props.push((owner, name));
            }
        }
        Model {
            supers,
            rels,
            props,
        }
    }

    pub fn class_count(&self) -> usize {
        self.supers.len()
    }

    pub fn is_sub(&self, class: usize, ancestor: usize) -> bool {
        class == ancestor || self.supers[class].iter().any(|&s| self.is_sub(s, ancestor))
    }

    /// Would an edge of relationship `rel` run from a `x` node to a `y` node?
    pub fn edge_ok(&self, rel: usize, x: usize, y: usize) -> bool {
        let r = &self.rels[rel];
        r.from.is_none_or(|f| self.is_sub(x, f)) && r.to.is_none_or(|t| self.is_sub(y, t))
    }

    /// The legal hops, stated from the edge's point of view: `out` follows the
    /// edge from the current node, `in` follows it backwards, `both` either.
    pub fn hop_ok(&self, rel: usize, dir: Direction, cur: usize, to: usize) -> bool {
        match dir {
            Direction::Out => self.edge_ok(rel, cur, to),
            Direction::In => self.edge_ok(rel, to, cur),
            Direction::Both => self.edge_ok(rel, cur, to) || self.edge_ok(rel, to, cur),
        }
    }

    pub fn hops_from(&self, cur: usize) -> Vec<(usize, Direction, usize)> {
        let mut hops = Vec::new();
        for rel in 0..self.rels.len() {
            for dir in DIRECTIONS {
                for to in 0..self.class_count() {
                    if self.hop_ok(rel, dir, cur, to) {
                        hops.push((rel, dir, to));
                    }
                }
            }
        }
        hops
    }

    /// Property names visible on `class`, including inherited ones.
    pub fn props_of(&self, class: usize) -> Vec<String> {
        let mut names: Vec<String> = self
            .props
            .iter()
            .filter(|(owner, _)| self.is_sub(class, *owner))
            .map(|(_, name)| name.clone())
            .collect();
        names.sort();
        names.dedup();
        names
    }

    pub fn ontology(&self) -> CanonicalOntology {
        CanonicalOntology {
            classes: (0..self.class_count())
                .map(|i| ClassDef {
                    name: class_name(i),
                    iri: None,
                    super_classes: self.supers[i].iter().map(|&s| class_name(s)).collect(),
                    description: None,
                    irdi: None,
                    exact_mappings: vec![],
                })
                .collect(),
            relationships: self
                .rels
                .iter()
                .enumerate()
                .map(|(i, r)| RelDef {
                    name: rel_name(i),
                    iri: None,
                    from_class: r.from.map(class_name),
                    to_class: r.to.map(class_name),
                    direction: RelDirection::Out,
                    properties: vec![],
                })
                .collect(),
            properties: self
                .props
                .iter()
                .map(|(owner, name)| PropertyDef {
                    name: name.clone(),
                    iri: None,
                    owner_class: class_name(*owner),
                    datatype: Datatype::String,
                    required: false,
                    unique: false,
                    identifier: false,
                    unit: None,
                    irdi: None,
                    exact_mappings: vec![],
                })
                .collect(),
            constraints: vec![],
            namespaces: Default::default(),
            source: Default::default(),
        }
    }
}

pub fn node(class: usize, alias: &str) -> NodeRef {
    NodeRef {
        class: class_name(class),
        alias: alias.into(),
    }
}

pub fn step(rel: usize, direction: Direction, to: NodeRef) -> TraverseStep {
    TraverseStep {
        relationship: rel_name(rel),
        direction,
        from: None,
        to,
        alias: None,
        min_hops: None,
        max_hops: None,
    }
}

/// One filter on a random bound alias, or `None` when that alias's class has
/// no property. String values get a unique `LIT<n>~` prefix: that marker never
/// occurs in emitted Cypher, so its presence there would mean a value leaked.
fn make_filter(
    model: &Model,
    p: &mut Picker,
    values: &[Value],
    bound: &[(String, usize)],
    lit: &mut usize,
) -> Option<FilterExpr> {
    let (alias, class) = &bound[p.pick(bound.len())];
    let props = model.props_of(*class);
    let op = OPS[p.pick(OPS.len())];
    let raw = values[p.pick(values.len())].clone();
    let prop_pick = p.pick(props.len().max(1));
    let value = match raw {
        Value::String(s) => {
            *lit += 1;
            Value::String(format!("LIT{lit}~{s}"))
        }
        other => other,
    };
    props.get(prop_pick).map(|property| FilterExpr {
        alias: alias.clone(),
        property: property.clone(),
        op,
        value,
    })
}

/// Build an Intent that is valid under `model`. With `force_sub` the start
/// class is class 0 and the Intent carries one or two correlated `not_exists`
/// sub-patterns (the first starts at the main start alias and hops
/// along relationship 0).
pub fn build_intent(model: &Model, p: &mut Picker, values: &[Value], force_sub: bool) -> Intent {
    let start_class = if force_sub {
        0
    } else {
        p.pick(model.class_count())
    };
    let mut bound: Vec<(String, usize)> = vec![("a0".into(), start_class)];
    let mut traverse = Vec::new();
    let mut cur = start_class;
    for k in 1..=p.pick(4) {
        let hops = model.hops_from(cur);
        if hops.is_empty() {
            break;
        }
        let (rel, dir, to) = hops[p.pick(hops.len())];
        let alias = format!("a{k}");
        let long = p.pick(4) == 0;
        let max = 1 + p.pick(3) as u32;
        let mut s = step(rel, dir, node(to, &alias));
        if long {
            s.min_hops = Some(1);
            s.max_hops = Some(max);
        }
        traverse.push(s);
        bound.push((alias, to));
        cur = to;
    }

    let mut lit = 0usize;
    let mut filter = Vec::new();
    for _ in 0..p.pick(4) {
        if let Some(f) = make_filter(model, p, values, &bound, &mut lit) {
            filter.push(f);
        }
    }

    let mut returns = Vec::new();
    for i in 0..1 + p.pick(3) {
        let (alias, class) = bound[p.pick(bound.len())].clone();
        let props = model.props_of(class);
        let kind = p.pick(5);
        let property = props.get(p.pick(props.len().max(1))).cloned();
        let named = p.pick(3) == 0;
        let (property, aggregate) = match (kind, property) {
            (0, _) => (None, Some(AggregateFn::Count)),
            (1, Some(prop)) => (Some(prop), Some(AggregateFn::Collect)),
            (_, Some(prop)) => (Some(prop), None),
            (_, None) => (None, Some(AggregateFn::Count)),
        };
        returns.push(ReturnItem {
            alias,
            property,
            aggregate,
            as_name: named.then(|| format!("out{i}")),
        });
    }

    let descending = p.pick(2) == 0;
    let order_by = (p.pick(4) == 0).then(|| match &returns[0].as_name {
        Some(name) => OrderBy {
            alias: name.clone(),
            property: None,
            descending,
        },
        None => OrderBy {
            alias: returns[0].alias.clone(),
            property: returns[0].property.clone(),
            descending,
        },
    });

    let mut not_exists = Vec::new();
    let mut next_sub_alias = 0usize;
    let wanted = if force_sub { 1 + p.pick(2) } else { p.pick(3) };
    for _ in 0..wanted {
        let (c_alias, c_class) = if force_sub && not_exists.is_empty() {
            bound[0].clone()
        } else {
            bound[p.pick(bound.len())].clone()
        };
        let hops = model.hops_from(c_class);
        if hops.is_empty() {
            continue;
        }
        let first = if force_sub && not_exists.is_empty() {
            (0, Direction::Out, 1)
        } else {
            hops[p.pick(hops.len())]
        };
        let mut sub_bound = vec![(c_alias.clone(), c_class)];
        let mut sub_steps = Vec::new();
        let mut hop = Some(first);
        while let Some((rel, dir, to)) = hop {
            let alias = format!("s{next_sub_alias}");
            next_sub_alias += 1;
            sub_steps.push(step(rel, dir, node(to, &alias)));
            sub_bound.push((alias, to));
            let more = model.hops_from(to);
            hop = if sub_steps.len() < 2 && p.pick(3) == 0 && !more.is_empty() {
                Some(more[p.pick(more.len())])
            } else {
                None
            };
        }
        let mut sub_filter = Vec::new();
        for _ in 0..p.pick(3) {
            if let Some(f) = make_filter(model, p, values, &sub_bound, &mut lit) {
                sub_filter.push(f);
            }
        }
        not_exists.push(SubPattern {
            start: node(c_class, &c_alias),
            traverse: sub_steps,
            filter: sub_filter,
        });
    }

    let optional = not_exists.is_empty() && p.pick(4) == 0;
    let distinct = p.pick(2) == 0;
    let limit = (p.pick(2) == 0).then(|| p.pick(1000) as u32);
    let skip = (p.pick(3) == 0).then(|| p.pick(50) as u32);

    Intent {
        start: node(start_class, "a0"),
        traverse,
        filter,
        not_exists,
        r#return: returns,
        order_by,
        limit,
        skip,
        optional,
        distinct,
    }
}

/// The filter values of an Intent in parameter order: main filters first, then
/// each `not_exists` entry's filters.
pub fn filter_values(intent: &Intent) -> Vec<&Value> {
    intent
        .filter
        .iter()
        .chain(intent.not_exists.iter().flat_map(|s| s.filter.iter()))
        .map(|f| &f.value)
        .collect()
}
