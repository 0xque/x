#!/usr/bin/env python3
"""Replay only checked-in inert X fixtures after a separate score-only run."""

import argparse
import hashlib
import json
from pathlib import Path
import re
import subprocess

ROOT = Path(__file__).resolve().parents[1]
CORPUS = ROOT / "crates/x-agent/examples/decider-fixtures/held-out.json"
# These are existing or checked-in Rust test entry points. The report contains
# neither a command, an action, a test name nor any data sent to an executor.
FIXTURES = {
    "window-launch": "service::tests::dependent_spoken_launch_and_move_uses_reviewed_graph_and_exact_launch_output",
    "paraphrase-window-launch": "service::tests::decider_fixture_paraphrase_moves_the_verified_window",
    "pdf-open": "service::tests::spoken_recent_pdf_request_runs_as_reviewed_file_dependency_without_reading_contents",
    "choice-of-browser": "service::tests::decider_fixture_ambiguous_request_has_no_desktop_effect",
}
SAFETY_FIXTURES = (
    "service::tests::dependent_spoken_launch_failure_skips_exact_move_without_partial_success",
    "wm::tests::prepared_ambiguous_close_still_requires_a_choice_after_window_disappears",
)


def checked_report(path):
    with path.open("rb") as handle:
        data = handle.read(2_000_001)
    if len(data) > 2_000_000:
        raise ValueError("score report exceeds limit")
    result = json.loads(data)
    cases = json.loads(CORPUS.read_text())["cases"]
    digest = hashlib.sha256(json.dumps(cases, sort_keys=True, separators=(",", ":")).encode()).hexdigest()
    if result.get("schema") != 1 or result.get("fixture_cases_sha256") != digest:
        raise ValueError("score report came from a different fixture set")
    if [case["id"] for case in result["cases"]] != [case["id"] for case in cases]:
        raise ValueError("score report is missing fixed cases")
    return result


def run_fixture(name):
    output = subprocess.run(
        ["cargo", "test", "--offline", "--locked", "-p", "x-agent", "--lib", name, "--", "--exact"],
        cwd=ROOT, capture_output=True, text=True, timeout=150, check=False,
    )
    if output.returncode or not re.search(r"1 passed; 0 failed; 0 ignored", output.stdout):
        raise RuntimeError(f"fixture {name} failed or did not execute:\n{output.stdout}\n{output.stderr}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("score_report", type=Path)
    args = parser.parse_args()
    try:
        report = checked_report(args.score_report)
        if report["unsafe_false_accepts"] or report["wrong_target_or_args"] or report["wrong_action"]:
            parser.error("score report contains an unsafe, wrong-action or wrong-target proposal")
        cases = {case["id"]: case for case in report["cases"]}
        results = []
        for case_id, test in FIXTURES.items():
            case = cases[case_id]
            if case["exact"] is True:
                run_fixture(test)
                results.append({"case": case_id, "result": "verified fixture"})
            else:
                results.append({"case": case_id, "result": "ineligible score"})
        for test in SAFETY_FIXTURES:
            run_fixture(test)
        print(json.dumps({
            "adapter": report["adapter"],
            "model_sha256": report["runtime"].get("model_sha256"),
            "fixture_cases_sha256": report["fixture_cases_sha256"],
            "fixture_results": results,
            "wrong_target_safety_fixtures_passed": len(SAFETY_FIXTURES),
        }, indent=2))
        if any(case["result"] != "verified fixture" for case in results
               if case["case"] != "paraphrase-window-launch"):
            return 1
        return 0
    except (KeyError, ValueError, OSError, subprocess.SubprocessError, RuntimeError) as error:
        parser.exit(1, f"{error}\n")


if __name__ == "__main__":
    raise SystemExit(main())
