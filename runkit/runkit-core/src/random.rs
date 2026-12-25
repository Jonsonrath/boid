//! Seeded random input for the tests of the parsers (`testkit` feature; also used by the GUI).
//!
//! By default each target runs a fixed set of cases, the same every time. With
//! `RUNKIT_FUZZ_SECS=N` it goes on with new cases for N seconds (docs/TESTING.md).

use std::time::{Duration, Instant};

use proptest::prelude::*;
use proptest::sample::select;
use proptest::test_runner::{Config as Proptest, RngAlgorithm, TestRng, TestRunner};

/// Cases per target in a normal test run.
const CASES: u32 = 256;

pub fn run<S: Strategy>(input: S, check: impl Fn(S::Value)) {
    let secs = std::env::var("RUNKIT_FUZZ_SECS")
        .ok()
        .and_then(|s| s.parse().ok());
    let end = Instant::now() + Duration::from_secs(secs.unwrap_or(0));
    let mut cases = 0_u64;
    for batch in 0_u64.. {
        let config = Proptest {
            cases: CASES,
            failure_persistence: None,
            ..Proptest::default()
        };
        // a runner counts its passed cases, so each batch needs its own, with its own seed
        let mut seed = [7; 32];
        seed[..8].copy_from_slice(&batch.to_le_bytes());
        let rng = TestRng::from_seed(RngAlgorithm::ChaCha, &seed);
        let mut runner = TestRunner::new_with_rng(config, rng);
        // a panic inside `check` is a failure that proptest shrinks
        runner
            .run(&input, |v| {
                check(v);
                Ok(())
            })
            .unwrap_or_else(|e| panic!("{e}"));
        cases += u64::from(CASES);
        if Instant::now() >= end {
            break;
        }
    }
    if secs.is_some() {
        println!("{cases} cases");
    }
}

/// Text made of the words a parser knows, hostile characters and anything else.
pub fn soup(words: &'static [&'static str]) -> impl Strategy<Value = String> {
    const HOSTILE: &[&str] = &[
        " ",
        " ",
        "\n",
        "\n",
        "\t",
        "\r",
        "\0",
        "\u{1b}[31m",
        "\u{7f}",
        "\u{9b}",
        "\"",
        "'",
        "\\",
        "=",
        ":",
        "#",
        "-",
        "..",
        "/",
        "é",
        "0",
        "1",
        "-1",
        "4294967296",
        "9223372036854775807",
        "ffffffffffffffff",
    ];
    let piece = prop_oneof![
        6 => select(words).prop_map(str::to_owned),
        4 => select(HOSTILE).prop_map(str::to_owned),
        1 => any::<char>().prop_map(String::from),
    ];
    proptest::collection::vec(piece, 0..120).prop_map(|v| v.concat())
}
