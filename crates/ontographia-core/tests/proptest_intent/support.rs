// Shared proptest configuration and generators.
//
// The seed, RNG algorithm, case budget and shrink budget are set explicitly, so
// the PROPTEST_* environment variables cannot change them and every run draws
// the same inputs for the locked proptest version. Failure persistence is off,
// so a run never writes regression files into the working tree; a shrunk
// counterexample is printed in the failure message instead.

use proptest::collection::vec;
use proptest::prelude::*;
use proptest::sample::select;
use proptest::test_runner::{Config, RngAlgorithm, RngSeed};
use serde_json::{json, Value};

pub const SEED: u64 = 178;
pub const CASES: u32 = 256;
const MAX_SHRINK_ITERS: u32 = 1024;
const MAX_SHRINK_TIME_MS: u32 = 10_000;

pub fn config() -> Config {
    Config {
        cases: CASES,
        rng_algorithm: RngAlgorithm::ChaCha,
        rng_seed: RngSeed::Fixed(SEED),
        failure_persistence: None,
        max_shrink_iters: MAX_SHRINK_ITERS,
        max_shrink_time: MAX_SHRINK_TIME_MS,
        ..Config::default()
    }
}

/// Filter values that look like Cypher fragments, quotes, parameter names or
/// existing identifiers.
const HOSTILE_VALUES: [&str; 10] = [
    "x' OR '1'='1",
    "\"}) DETACH DELETE n //",
    "$param_0",
    "`a`.b",
    "MATCH (n) RETURN n",
    "n.name",
    "} RETURN 1 //",
    "\\",
    "\n",
    "",
];

/// Identifier strings that are never a valid unquoted Cypher identifier.
pub const HOSTILE_IDENTS: [&str; 9] = [
    "a b",
    "1abc",
    "a`b",
    "a-b",
    "",
    "é",
    "a;b",
    "x) DETACH DELETE n //",
    "a.b",
];

fn arb_value() -> impl Strategy<Value = Value> {
    prop_oneof![
        3 => select(HOSTILE_VALUES.to_vec()).prop_map(|s| Value::String(s.to_string())),
        2 => any::<String>().prop_map(Value::String),
        2 => any::<i64>().prop_map(|n| json!(n)),
        1 => any::<bool>().prop_map(Value::Bool),
        1 => Just(Value::Null),
        1 => vec(any::<i64>().prop_map(|n| json!(n)), 0..4).prop_map(Value::Array),
        1 => vec(any::<String>().prop_map(Value::String), 0..3).prop_map(Value::Array),
    ]
}

/// Entropy for one test case: `picks` drive every structural choice (ontology
/// shape, Intent shape, mutation site) and `values` is the pool of filter
/// values. Shrinking moves `picks` toward zero, which yields the smallest
/// ontology and Intent.
#[derive(Debug, Clone)]
pub struct Plan {
    pub picks: Vec<u16>,
    pub values: Vec<Value>,
}

pub fn arb_plan() -> impl Strategy<Value = Plan> {
    (vec(any::<u16>(), 64..=256), vec(arb_value(), 6..=8))
        .prop_map(|(picks, values)| Plan { picks, values })
}

/// Reads `picks` as a deterministic stream of bounded choices.
pub struct Picker<'a> {
    picks: &'a [u16],
    pos: usize,
}

impl<'a> Picker<'a> {
    pub fn new(picks: &'a [u16]) -> Self {
        Self { picks, pos: 0 }
    }

    /// A choice in `0..n` (always `0` when `n <= 1`); every call consumes one pick.
    pub fn pick(&mut self, n: usize) -> usize {
        let raw = usize::from(self.picks[self.pos % self.picks.len()]);
        self.pos += 1;
        if n <= 1 {
            0
        } else {
            raw % n
        }
    }
}

/// A JSON value of bounded depth with Intent-shaped keys mixed with noise.
pub fn arb_json() -> impl Strategy<Value = Value> {
    let key = prop_oneof![
        3 => select(vec![
            "start", "traverse", "filter", "not_exists", "return", "order_by", "limit", "skip",
            "optional", "distinct", "class", "alias", "relationship", "direction", "to",
            "property", "op", "value", "aggregate", "as_name", "min_hops", "max_hops",
            "descending",
        ])
        .prop_map(String::from),
        1 => any::<String>(),
    ];
    arb_value().prop_recursive(4, 32, 4, move |inner| {
        prop_oneof![
            vec(inner.clone(), 0..4).prop_map(Value::Array),
            vec((key.clone(), inner), 0..5)
                .prop_map(|entries| Value::Object(entries.into_iter().collect())),
        ]
    })
}
