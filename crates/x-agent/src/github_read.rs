//! F02: explicit read-only inspection through the installed official GitHub CLI.
//! No arbitrary endpoint, shell, raw patch, model invocation or write authority.

use std::process::Command;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::cancellation::Cancellation;
use crate::github_publish::Published;

const LIMIT: Duration = Duration::from_secs(5);
const MAX_CHECKS: usize = 100;
const MAX_FILES: usize = 50;
const FIELDS: &str = "number,url,title,state,isDraft,headRefOid,baseRefName,mergeCommit,mergeable,reviewDecision,statusCheckRollup,changedFiles,files,additions,deletions";

#[derive(Serialize)]
pub struct Report {
    pub account: String,
    pub repository: String,
    pub number: u32,
    pub url: String,
    pub title: String,
    pub state: String,
    pub draft: bool,
    pub head_commit: String,
    pub base: String,
    pub merge_commit: Option<String>,
    pub mergeability: String,
    pub review_decision: String,
    pub checks: Vec<Check>,
    pub reported_checks: usize,
    pub checks_truncated: bool,
    pub files: Vec<FileChange>,
    pub changed_files: u32,
    pub file_details_complete: bool,
    pub additions: u64,
    pub deletions: u64,
    pub observed_at: u64,
    pub read_only: bool,
    pub note: &'static str,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Check {
    pub kind: String,
    pub name: String,
    pub status: String,
    pub conclusion: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CiState {
    Passing,
    Failing,
    Pending,
    Incomplete,
    NoChecks,
}

impl CiState {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Passing => "passing",
            Self::Failing => "failing",
            Self::Pending => "pending",
            Self::Incomplete => "incomplete",
            Self::NoChecks => "no checks reported",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct CiSummary {
    pub repository: String,
    pub number: u32,
    pub url: String,
    pub head_commit: String,
    pub state: CiState,
    pub total: usize,
    pub passing: usize,
    pub skipped_or_neutral: usize,
    pub failing: usize,
    pub pending: usize,
    pub unknown: usize,
    pub checks_truncated: bool,
    pub observed_at: u64,
    pub read_only: bool,
    pub note: &'static str,
}

#[derive(Deserialize, Serialize)]
pub struct FileChange {
    pub path: String,
    pub additions: u64,
    pub deletions: u64,
}

#[derive(Deserialize)]
struct Login {
    login: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Pull {
    number: u32,
    url: String,
    title: String,
    state: String,
    is_draft: bool,
    head_ref_oid: String,
    base_ref_name: String,
    merge_commit: Option<MergeCommit>,
    mergeable: String,
    review_decision: String,
    status_check_rollup: Vec<Value>,
    changed_files: u32,
    files: Vec<FileChange>,
    additions: u64,
    deletions: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CiPull {
    number: u32,
    url: String,
    head_ref_oid: String,
    status_check_rollup: Vec<Value>,
}

#[derive(Deserialize)]
struct MergeCommit {
    oid: String,
}

pub(crate) fn account_ok(login: &str) -> bool {
    (1..=39).contains(&login.len())
        && !login.starts_with('-')
        && !login.ends_with('-')
        && login
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
}

pub(crate) fn head_ok(head: &str) -> bool {
    head.len() == 40 && crate::worktrees::valid_commit(head)
}

pub(crate) fn repository_ok(repo: &str) -> bool {
    let Some((owner, name)) = repo.split_once('/') else {
        return false;
    };
    account_ok(owner)
        && (1..=100).contains(&name.len())
        && !matches!(name, "." | "..")
        && !name.starts_with('-')
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
}

fn display(text: &str, limit: usize) -> String {
    text.chars()
        .filter(|ch| {
            !ch.is_control() && !matches!(*ch, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
        .take(limit)
        .collect()
}

trait Reader {
    fn run(&self, args: &[&str]) -> Result<Vec<u8>, String>;
}

struct Gh<'a> {
    stop: Option<&'a Cancellation>,
}

impl Reader for Gh<'_> {
    fn run(&self, args: &[&str]) -> Result<Vec<u8>, String> {
        let mut command = Command::new("gh");
        command
            .args(args)
            .env("GH_HOST", "github.com")
            .env("GH_PROMPT_DISABLED", "1")
            .env("GH_NO_UPDATE_NOTIFIER", "1")
            .env("GH_NO_EXTENSION_UPDATE_NOTIFIER", "1")
            .env("GH_PAGER", "cat")
            .env("NO_COLOR", "1")
            .env_remove("GH_DEBUG")
            .env_remove("GH_FORCE_TTY")
            .env_remove("GH_REPO");
        // Use the person's installed CLI and its existing credential storage.
        // Never read a token, run a login flow, or echo process stderr.
        let (ok, output) = crate::desktop::capture_scoped(&mut command, LIMIT, self.stop)
            .map_err(|_| "GitHub CLI is missing, timed out, or returned oversized output")?;
        if !ok {
            return Err(
                "GitHub read failed: check account authentication, repository access, network or API rate limit".into(),
            );
        }
        Ok(output)
    }
}

fn account(reader: &dyn Reader, expected: &str) -> Result<String, String> {
    let bytes = reader.run(&["api", "--hostname", "github.com", "--method", "GET", "user"])?;
    let login: Login =
        serde_json::from_slice(&bytes).map_err(|_| "GitHub did not report an account identity")?;
    if !account_ok(&login.login) || !login.login.eq_ignore_ascii_case(expected) {
        return Err("The authenticated GitHub account does not match the requested account".into());
    }
    Ok(login.login)
}

fn check(value: &Value) -> Check {
    let field = |key: &str| {
        display(
            value.get(key).and_then(Value::as_str).unwrap_or("unknown"),
            180,
        )
    };
    let kind = field("__typename");
    match kind.as_str() {
        "CheckRun" => Check {
            kind,
            name: field("name"),
            status: field("status"),
            conclusion: field("conclusion"),
        },
        "StatusContext" => Check {
            kind,
            name: field("context"),
            status: field("state"),
            conclusion: "not_applicable".into(),
        },
        _ => Check {
            kind: "unknown".into(),
            name: "Unrecognized check metadata".into(),
            status: "unknown".into(),
            conclusion: "unknown".into(),
        },
    }
}

pub fn inspect(repository: &str, number: u32, expected_account: &str) -> Result<Report, String> {
    inspect_with(repository, number, expected_account, &Gh { stop: None })
}

pub fn inspect_ci(
    repository: &str,
    number: u32,
    expected_account: &str,
    expected_head: &str,
) -> Result<CiSummary, String> {
    inspect_ci_with(
        repository,
        number,
        expected_account,
        expected_head,
        &Gh { stop: None },
    )
}

pub(crate) type PublishedCiReader =
    dyn Fn(&Published, &Cancellation) -> Result<CiSummary, String> + Send + Sync;

pub(crate) fn inspect_published_ci(
    pr: &Published,
    stop: &Cancellation,
) -> Result<CiSummary, String> {
    inspect_ci_with(
        &pr.repository,
        pr.number,
        &pr.account,
        &pr.commit,
        &Gh { stop: Some(stop) },
    )
}

fn inspect_ci_with(
    repository: &str,
    number: u32,
    expected_account: &str,
    expected_head: &str,
    reader: &dyn Reader,
) -> Result<CiSummary, String> {
    if !head_ok(expected_head) {
        return Err("CI inspection requires one exact full GitHub commit".into());
    }
    let observed_account = read_account(repository, number, expected_account, reader)?;
    let mut pr: CiPull = read_pull(
        repository,
        number,
        "number,url,headRefOid,statusCheckRollup",
        reader,
    )?;
    pr.url = verified_url(repository, number, pr.number, &pr.url)?;
    if pr.head_ref_oid != expected_head {
        return Err("The pull request head changed; inspect the new exact commit instead".into());
    }
    recheck_account(reader, expected_account, &observed_account)?;
    Ok(summarize_ci(repository, pr))
}

fn summarize_ci(repository: &str, pr: CiPull) -> CiSummary {
    let total = pr.status_check_rollup.len();
    let checks_truncated = total > MAX_CHECKS;
    let mut passing = 0usize;
    let mut skipped_or_neutral = 0usize;
    let mut failing = 0usize;
    let mut pending = 0usize;
    let mut unknown = 0usize;
    for check in pr.status_check_rollup.iter().take(MAX_CHECKS).map(check) {
        let kind = check.kind.to_ascii_uppercase();
        let status = check.status.to_ascii_uppercase();
        let conclusion = check.conclusion.to_ascii_uppercase();
        if kind == "CHECKRUN" {
            if status != "COMPLETED" {
                if matches!(
                    status.as_str(),
                    "QUEUED" | "IN_PROGRESS" | "WAITING" | "PENDING" | "REQUESTED"
                ) {
                    pending += 1;
                } else {
                    unknown += 1;
                }
            } else if conclusion == "SUCCESS" {
                passing += 1;
            } else if matches!(conclusion.as_str(), "NEUTRAL" | "SKIPPED") {
                skipped_or_neutral += 1;
            } else if matches!(
                conclusion.as_str(),
                "FAILURE"
                    | "CANCELLED"
                    | "TIMED_OUT"
                    | "ACTION_REQUIRED"
                    | "STARTUP_FAILURE"
                    | "STALE"
            ) {
                failing += 1;
            } else {
                unknown += 1;
            }
        } else if kind == "STATUSCONTEXT" {
            match status.as_str() {
                "SUCCESS" => passing += 1,
                "FAILURE" | "ERROR" => failing += 1,
                "PENDING" | "EXPECTED" => pending += 1,
                _ => unknown += 1,
            }
        } else {
            unknown += 1;
        }
    }

    let state = if failing > 0 {
        CiState::Failing
    } else if total == 0 {
        CiState::NoChecks
    } else if checks_truncated || unknown > 0 {
        CiState::Incomplete
    } else if pending > 0 {
        CiState::Pending
    } else if passing > 0 && passing + skipped_or_neutral == total {
        CiState::Passing
    } else {
        CiState::Incomplete
    };

    CiSummary {
        repository: repository.into(),
        number: pr.number,
        url: pr.url,
        head_commit: pr.head_ref_oid,
        state,
        total,
        passing,
        skipped_or_neutral,
        failing,
        pending,
        unknown,
        checks_truncated,
        observed_at: observed_at(),
        read_only: true,
        note: "Exact-head GitHub check metadata only; no logs, annotations, tokens or write authority were read.",
    }
}

fn read_account(
    repository: &str,
    number: u32,
    expected_account: &str,
    reader: &dyn Reader,
) -> Result<String, String> {
    if !repository_ok(repository) || number == 0 || !account_ok(expected_account) {
        return Err("Enter a GitHub owner/repository, nonzero PR number and exact login".into());
    }
    account(reader, expected_account)
}

fn read_pull<T: serde::de::DeserializeOwned>(
    repository: &str,
    number: u32,
    fields: &str,
    reader: &dyn Reader,
) -> Result<T, String> {
    let target = format!("github.com/{repository}");
    let number_arg = number.to_string();
    let bytes = reader.run(&[
        "pr",
        "view",
        &number_arg,
        "--repo",
        &target,
        "--json",
        fields,
    ])?;
    serde_json::from_slice(&bytes)
        .map_err(|_| "GitHub returned incomplete or invalid PR metadata".into())
}

fn verified_url(repository: &str, number: u32, observed: u32, url: &str) -> Result<String, String> {
    let expected_url = format!("https://github.com/{repository}/pull/{number}");
    if observed != number || !url.eq_ignore_ascii_case(&expected_url) {
        return Err("GitHub returned a changed or unsupported PR identity".into());
    }
    Ok(expected_url)
}

fn recheck_account(reader: &dyn Reader, expected: &str, observed: &str) -> Result<(), String> {
    if account(reader, expected)? != observed {
        return Err("GitHub account changed during inspection".into());
    }
    Ok(())
}

fn observed_at() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_secs())
}

fn inspect_with(
    repository: &str,
    number: u32,
    expected_account: &str,
    reader: &dyn Reader,
) -> Result<Report, String> {
    let observed_account = read_account(repository, number, expected_account, reader)?;
    let pr: Pull = read_pull(repository, number, FIELDS, reader)?;
    let expected_url = verified_url(repository, number, pr.number, &pr.url)?;
    if !head_ok(&pr.head_ref_oid)
        || !matches!(pr.state.as_str(), "OPEN" | "CLOSED" | "MERGED")
        || !matches!(
            pr.mergeable.as_str(),
            "MERGEABLE" | "CONFLICTING" | "UNKNOWN"
        )
    {
        return Err("GitHub returned a changed or unsupported PR identity".into());
    }
    // Detect an account switch while this read was in flight. No mutation
    // authority follows even when the account and all checks appear healthy.
    recheck_account(reader, expected_account, &observed_account)?;
    let reported_checks = pr.status_check_rollup.len();
    let file_details_complete =
        pr.files.len() == pr.changed_files as usize && pr.files.len() <= MAX_FILES;
    Ok(Report {
        account: observed_account,
        repository: repository.into(),
        number,
        url: expected_url,
        title: display(&pr.title, 300),
        state: pr.state,
        draft: pr.is_draft,
        head_commit: pr.head_ref_oid,
        base: display(&pr.base_ref_name, 200),
        merge_commit: pr
            .merge_commit
            .map(|commit| commit.oid)
            .filter(|oid| head_ok(oid)),
        mergeability: pr.mergeable,
        review_decision: display(&pr.review_decision, 80),
        checks: pr
            .status_check_rollup
            .iter()
            .take(MAX_CHECKS)
            .map(check)
            .collect(),
        reported_checks,
        checks_truncated: reported_checks > MAX_CHECKS,
        files: pr
            .files
            .into_iter()
            .take(MAX_FILES)
            .map(|mut file| {
                file.path = display(&file.path, 400);
                file
            })
            .collect(),
        changed_files: pr.changed_files,
        file_details_complete,
        additions: pr.additions,
        deletions: pr.deletions,
        observed_at: observed_at(),
        read_only: true,
        note: "Observed CLI metadata only; checks may be incomplete or stale. This is not proof of code correctness, merge readiness, or permission to write.",
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::cell::RefCell;
    use std::collections::VecDeque;

    struct Fake {
        responses: RefCell<VecDeque<Value>>,
        calls: RefCell<Vec<Vec<String>>>,
    }

    impl Reader for Fake {
        fn run(&self, args: &[&str]) -> Result<Vec<u8>, String> {
            self.calls
                .borrow_mut()
                .push(args.iter().map(|arg| (*arg).into()).collect());
            let response = self
                .responses
                .borrow_mut()
                .pop_front()
                .ok_or("Unexpected request")?;
            serde_json::to_vec(&response).map_err(|error| error.to_string())
        }
    }

    fn fake(responses: Vec<Value>) -> Fake {
        Fake {
            responses: RefCell::new(responses.into()),
            calls: RefCell::new(vec![]),
        }
    }

    fn pr() -> Value {
        json!({
            "number": 7, "url": "https://github.com/example/repo/pull/7",
            "title": "Review fixture", "state": "OPEN", "isDraft": false,
            "headRefOid": "a".repeat(40), "baseRefName": "main",
            "mergeable": "UNKNOWN", "reviewDecision": "REVIEW_REQUIRED",
            "statusCheckRollup": [
                {"__typename":"CheckRun", "name":"Linux", "status":"COMPLETED", "conclusion":"SUCCESS"},
                {"__typename":"StatusContext", "context":"legacy", "state":"PENDING"}
            ],
            "changedFiles": 2, "files": [{"path":"src/main.rs", "additions":2, "deletions":1}],
            "additions": 2, "deletions": 1
        })
    }

    #[test]
    fn exact_read_uses_fixed_commands_and_distinguishes_partial_metadata() {
        let reader = fake(vec![
            json!({"login":"owner"}),
            pr(),
            json!({"login":"owner"}),
        ]);
        let result = inspect_with("example/repo", 7, "owner", &reader).unwrap();
        assert_eq!(result.head_commit, "a".repeat(40));
        assert_eq!(result.checks.len(), 2);
        assert_eq!(result.checks[0].conclusion, "SUCCESS");
        assert_eq!(result.checks[1].status, "PENDING");
        assert!(!result.file_details_complete);
        assert_eq!(result.mergeability, "UNKNOWN");
        assert!(result.read_only);
        let calls = reader.calls.borrow();
        assert_eq!(
            calls[0],
            ["api", "--hostname", "github.com", "--method", "GET", "user"]
        );
        assert_eq!(
            calls[1][..5],
            ["pr", "view", "7", "--repo", "github.com/example/repo"]
        );
        assert_eq!(calls[2], calls[0]);
    }

    #[test]
    fn rejects_wrong_account_and_repository_before_reading_pr() {
        let reader = fake(vec![json!({"login":"other"})]);
        assert!(inspect_with("example/repo", 7, "owner", &reader).is_err());
        assert_eq!(reader.calls.borrow().len(), 1);
        let reader = fake(vec![]);
        for repo in [
            "-x/repo",
            "https://github.com/example/repo",
            "owner/../repo",
            "owner/repo?x=1",
        ] {
            assert!(inspect_with(repo, 7, "owner", &reader).is_err());
        }
        assert!(reader.calls.borrow().is_empty());
    }

    #[test]
    fn rejects_stale_account_or_wrong_pr_identity() {
        let reader = fake(vec![
            json!({"login":"owner"}),
            pr(),
            json!({"login":"other"}),
        ]);
        assert!(inspect_with("example/repo", 7, "owner", &reader).is_err());
        let mut wrong = pr();
        wrong["url"] = json!("https://github.com/other/repo/pull/7");
        let reader = fake(vec![json!({"login":"owner"}), wrong]);
        assert!(inspect_with("example/repo", 7, "owner", &reader).is_err());
    }
    #[test]
    fn ci_summary_is_exact_head_and_requests_only_check_metadata() {
        let reader = fake(vec![
            json!({"login":"owner"}),
            pr(),
            json!({"login":"owner"}),
        ]);
        let summary =
            inspect_ci_with("example/repo", 7, "owner", &"a".repeat(40), &reader).unwrap();
        assert_eq!(summary.state, CiState::Pending);
        assert_eq!(
            (summary.passing, summary.pending, summary.failing),
            (1, 1, 0)
        );
        assert!(summary.read_only);
        assert_eq!(
            reader.calls.borrow()[1],
            [
                "pr",
                "view",
                "7",
                "--repo",
                "github.com/example/repo",
                "--json",
                "number,url,headRefOid,statusCheckRollup"
            ]
        );

        let reader = fake(vec![json!({"login":"owner"}), pr()]);
        let error =
            inspect_ci_with("example/repo", 7, "owner", &"b".repeat(40), &reader).unwrap_err();
        assert!(error.contains("head changed"));
        assert_eq!(reader.calls.borrow().len(), 2);

        let reader = fake(vec![
            json!({"login":"owner"}),
            pr(),
            json!({"login":"other"}),
        ]);
        assert!(inspect_ci_with("example/repo", 7, "owner", &"a".repeat(40), &reader).is_err());
        let mut wrong = pr();
        wrong["number"] = json!(8);
        let reader = fake(vec![json!({"login":"owner"}), wrong]);
        assert!(inspect_ci_with("example/repo", 7, "owner", &"a".repeat(40), &reader).is_err());
    }

    #[test]
    fn ci_summary_never_promotes_failure_unknown_truncation_or_empty_to_passing() {
        let ci = |status_check_rollup| {
            summarize_ci(
                "example/repo",
                CiPull {
                    number: 7,
                    url: "https://github.com/example/repo/pull/7".into(),
                    head_ref_oid: "a".repeat(40),
                    status_check_rollup,
                },
            )
        };
        let completed = |conclusion| {
            json!({
                "__typename": "CheckRun",
                "name": "Linux",
                "status": "COMPLETED",
                "conclusion": conclusion,
            })
        };

        assert_eq!(ci(vec![]).state, CiState::NoChecks);
        assert_eq!(ci(vec![completed("FAILURE")]).state, CiState::Failing);
        assert_eq!(
            ci(vec![completed("UNKNOWN_NEW_VALUE")]).state,
            CiState::Incomplete
        );
        assert_eq!(ci(vec![completed("SUCCESS")]).state, CiState::Passing);
        let unexecuted = ci(vec![completed("SKIPPED"), completed("NEUTRAL")]);
        assert_eq!(unexecuted.state, CiState::Incomplete);
        assert_eq!((unexecuted.passing, unexecuted.skipped_or_neutral), (0, 2));
        let mixed = ci(vec![completed("SUCCESS"), completed("SKIPPED")]);
        assert_eq!(mixed.state, CiState::Passing);
        assert_eq!((mixed.passing, mixed.skipped_or_neutral), (1, 1));
        let truncated = ci(vec![completed("SUCCESS"); MAX_CHECKS + 1]);
        assert!(truncated.checks_truncated);
        assert_eq!(truncated.state, CiState::Incomplete);
    }
}
