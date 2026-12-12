// Property tests for Intent validation and Cypher compilation (issue #178).
//
// Every property draws from one deterministic generator (see `support`): the
// proptest seed, RNG algorithm, case budget and shrink budget are pinned in
// code, so CI and local runs see the same inputs.

mod compile;
mod identifiers;
mod model;
mod not_exists;
mod orientation;
mod robustness;
mod support;
mod vocabulary;
