//! Emit immutable held-out rows and locally constructed choice candidates.

use std::time::Instant;

use serde_json::{Value, json};

fn main() {
    let corpus: Value =
        serde_json::from_str(include_str!("decider-fixtures/held-out.json")).expect("fixture JSON");
    let apps: Vec<(String, String)> =
        serde_json::from_value(corpus["applications"].clone()).expect("fixture app catalog");
    let cases = corpus["cases"].as_array().expect("fixture cases");
    for case in cases {
        let transcript = case["transcript"].as_str().expect("fixture transcript");
        let started = Instant::now();
        let plans = x_agent::decision::benchmark::proposals(transcript, &apps);
        println!(
            "{}",
            json!({"case": case, "plans": plans, "planning_ms": started.elapsed().as_secs_f64() * 1000.0})
        );
    }
}
