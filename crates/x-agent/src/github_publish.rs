//! Explicit, owner-reviewed publication of one immutable X-owned coding artifact.
//!
//! No shell, merge, force-push, token reader or arbitrary API surface.

use std::path::Path;
use std::process::Command;
use std::time::Duration;

use serde::Serialize;
use serde_json::Value;

use crate::cancellation::Cancellation;

mod transport;

const NETWORK_LIMIT: Duration = Duration::from_secs(45);

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Spec {
    pub repository: String,
    pub account: String,
    pub base: String,
    pub branch: String,
    pub commit: String,
    pub title: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Published {
    pub url: String,
    pub number: u32,
    pub repository: String,
    pub branch: String,
    pub commit: String,
    pub base: String,
    pub account: String,
}

pub trait Publisher: Send + Sync {
    fn publish(
        &self,
        checkout: &Path,
        remote: &str,
        spec: &Spec,
        stop: &Cancellation,
    ) -> Result<Published, String>;
}

pub struct GhPublisher;

fn capture(command: &mut Command, message: &str) -> Result<Vec<u8>, String> {
    let (ok, output) = crate::desktop::capture(command, NETWORK_LIMIT).map_err(|_| message)?;
    if !ok {
        return Err(message.into());
    }
    Ok(output)
}

fn configure_gh_environment(command: &mut Command) {
    command
        .env("GH_HOST", "github.com")
        .env("GH_PROMPT_DISABLED", "1")
        .env("GH_NO_UPDATE_NOTIFIER", "1")
        .env("GH_NO_EXTENSION_UPDATE_NOTIFIER", "1")
        .env("GH_PAGER", "cat")
        .env("NO_COLOR", "1")
        .env_remove("GH_DEBUG")
        .env_remove("GH_FORCE_TTY")
        .env_remove("GH_REPO");
}

fn gh() -> Command {
    let mut command = Command::new("gh");
    configure_gh_environment(&mut command);
    command
}

fn account(expected: &str) -> Result<(), String> {
    if !account_ok(expected) {
        return Err("Enter the exact GitHub login expected for publication".into());
    }
    let bytes = capture(
        gh().args(["api", "--hostname", "github.com", "--method", "GET", "user"]),
        "GitHub account verification failed",
    )?;
    let value: serde_json::Value =
        serde_json::from_slice(&bytes).map_err(|_| "GitHub did not report an account identity")?;
    let login = value
        .get("login")
        .and_then(serde_json::Value::as_str)
        .ok_or("GitHub did not report an account identity")?;
    if !login.eq_ignore_ascii_case(expected) {
        return Err("The authenticated GitHub account does not match the reviewed account".into());
    }
    Ok(())
}

fn parse_pr_url(url: &str, repository: &str) -> Result<(String, u32), String> {
    let expected = format!("https://github.com/{repository}/pull/");
    let trimmed = url.trim();
    let number = trimmed
        .strip_prefix(&expected)
        .and_then(|number| {
            (!number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit()))
                .then_some(number)
        })
        .and_then(|number| number.parse::<u32>().ok())
        .filter(|number| *number > 0)
        .ok_or("GitHub did not return the exact created pull request URL")?;
    Ok((trimmed.into(), number))
}

const PR_FIELDS: &str = "{number,html_url,state,head:{ref:.head.ref,sha:.head.sha,repo:.head.repo.full_name},base:{ref:.base.ref,repo:.base.repo.full_name},author:.user.login}";

fn api(method: &str, endpoint: &str) -> Command {
    let mut command = gh();
    command.args([
        "api",
        "--hostname",
        "github.com",
        "--method",
        method,
        endpoint,
    ]);
    command
}

fn ref_commit(spec: &Spec, branch: &str) -> Result<String, String> {
    let endpoint = format!("repos/{}/git/ref/heads/{branch}", spec.repository);
    let bytes = capture(
        &mut api("GET", &endpoint),
        "Could not verify the exact GitHub branch reference",
    )?;
    let value: Value = serde_json::from_slice(&bytes)
        .map_err(|_| "GitHub returned an invalid branch reference")?;
    let expected = format!("refs/heads/{branch}");
    if value["ref"].as_str() != Some(expected.as_str()) || value["object"]["type"] != "commit" {
        return Err("GitHub did not return the exact requested branch".into());
    }
    value["object"]["sha"]
        .as_str()
        .filter(|sha| crate::worktrees::valid_commit(sha))
        .map(str::to_owned)
        .ok_or_else(|| "GitHub did not return a valid branch commit".into())
}

fn branch_is_free(spec: &Spec) -> Result<(), String> {
    let endpoint = format!(
        "repos/{}/git/matching-refs/heads/{}",
        spec.repository, spec.branch
    );
    let bytes = capture(
        &mut api("GET", &endpoint),
        "Could not check the generated branch name",
    )?;
    let refs: Vec<Value> = serde_json::from_slice(&bytes)
        .map_err(|_| "GitHub returned invalid branch availability evidence")?;
    if !refs.is_empty() {
        return Err("The generated publication branch is not free; nothing was pushed".into());
    }
    Ok(())
}

fn pr_args(spec: &Spec, body: &str) -> Vec<String> {
    vec![
        "api".into(),
        "--hostname".into(),
        "github.com".into(),
        "--method".into(),
        "POST".into(),
        format!("repos/{}/pulls", spec.repository),
        "-f".into(),
        format!("base={}", spec.base),
        "-f".into(),
        format!("head={}", spec.branch),
        "-f".into(),
        format!("title={}", spec.title),
        "-f".into(),
        format!("body={body}"),
        "--jq".into(),
        PR_FIELDS.into(),
    ]
}

fn verify_pr(bytes: &[u8], spec: &Spec) -> Result<Published, String> {
    let value: Value = serde_json::from_slice(bytes)
        .map_err(|_| "GitHub returned invalid pull request identity evidence")?;
    let url = value["html_url"]
        .as_str()
        .ok_or("GitHub did not report a PR URL")?;
    let (url, number) = parse_pr_url(url, &spec.repository)?;
    let same_repo = |field: &Value| {
        field
            .as_str()
            .is_some_and(|repo| repo.eq_ignore_ascii_case(&spec.repository))
    };
    if value["number"].as_u64() != Some(u64::from(number))
        || value["state"] != "open"
        || value["head"]["ref"].as_str() != Some(spec.branch.as_str())
        || value["head"]["sha"].as_str() != Some(spec.commit.as_str())
        || !same_repo(&value["head"]["repo"])
        || value["base"]["ref"].as_str() != Some(spec.base.as_str())
        || !same_repo(&value["base"]["repo"])
        || !value["author"]
            .as_str()
            .is_some_and(|login| login.eq_ignore_ascii_case(&spec.account))
    {
        return Err(
            "Observed PR head, base, repository, or author differs from the reviewed publication"
                .into(),
        );
    }
    Ok(Published {
        url,
        number,
        repository: spec.repository.clone(),
        branch: spec.branch.clone(),
        commit: spec.commit.clone(),
        base: spec.base.clone(),
        account: spec.account.clone(),
    })
}

impl Publisher for GhPublisher {
    fn publish(
        &self,
        checkout: &Path,
        remote: &str,
        spec: &Spec,
        stop: &Cancellation,
    ) -> Result<Published, String> {
        validate_spec(spec)?;
        if !remote_ok(remote) {
            return Err("The reviewed GitHub remote name is invalid".into());
        }
        stop.check()?;
        let isolated = transport::IsolatedGit::new(checkout, &spec.commit)?;
        account(&spec.account)?;
        ref_commit(spec, &spec.base)?;
        branch_is_free(spec)?;
        stop.check()?;
        isolated.push(spec)?;
        // A successful push is not a PR and may not be undone automatically.
        let partial = || {
            format!(
                "Inspect https://github.com/{}/tree/{} for the exact reviewed commit {}.",
                spec.repository, spec.branch, spec.commit
            )
        };
        if stop.requested() {
            return Err(format!(
                "Stopped after the branch push; no PR creation was attempted. {}",
                partial()
            ));
        }
        account(&spec.account).map_err(|error| {
            format!(
                "Branch pushed, account recheck failed: {error}. {}",
                partial()
            )
        })?;
        let observed = ref_commit(spec, &spec.branch).map_err(|error| {
            format!(
                "Branch push completed, but ref verification failed: {error}. {}",
                partial()
            )
        })?;
        if observed != spec.commit {
            return Err(format!(
                "The observed remote branch does not contain the reviewed commit. {}",
                partial()
            ));
        }
        if stop.requested() {
            return Err(format!(
                "Stopped after verified branch push; no PR creation was attempted. {}",
                partial()
            ));
        }
        let body = format!(
            "Created by X from an explicitly reviewed immutable coding artifact.\n\nCommit: {}\n\nX does not merge this pull request automatically.",
            spec.commit
        );
        let bytes = capture(
            gh().args(pr_args(spec, &body)),
            "The branch was pushed, but PR creation failed or timed out; a PR may have been created",
        ).map_err(|error| format!("{error}. {}", partial()))?;
        let created = verify_pr(&bytes, spec).map_err(|error| {
            format!(
                "PR creation returned unverified identity: {error}. {}",
                partial()
            )
        })?;
        let endpoint = format!("repos/{}/pulls/{}", spec.repository, created.number);
        let observed = capture(
            api("GET", &endpoint).args(["--jq", PR_FIELDS]),
            "The PR was created but read-back failed",
        )
        .map_err(|error| format!("{error}. Inspect {}.", created.url))?;
        let verified = verify_pr(&observed, spec).map_err(|error| {
            format!(
                "The created PR could not be verified: {error}. Inspect {}.",
                created.url
            )
        })?;
        if verified != created {
            return Err(format!(
                "The created PR identity changed before read-back. Inspect {}.",
                created.url
            ));
        }
        Ok(verified)
    }
}

pub(crate) fn validate_target(repository: &str, account: &str, base: &str) -> Result<(), String> {
    if !crate::github_read::repository_ok(repository) {
        return Err("Enter an exact GitHub owner/repository".into());
    }
    if !account_ok(account) {
        return Err("Enter the exact GitHub account login".into());
    }
    if !branch_ok(base) {
        return Err("Enter a valid exact GitHub base branch".into());
    }
    Ok(())
}

pub fn validate_spec(spec: &Spec) -> Result<(), String> {
    validate_target(&spec.repository, &spec.account, &spec.base)?;
    if !branch_ok(&spec.branch) || !spec.branch.starts_with("x/") || spec.base == spec.branch {
        return Err("GitHub base and publication branch names are invalid or identical".into());
    }
    if !crate::worktrees::valid_commit(&spec.commit) {
        return Err("Publication requires one exact full artifact commit".into());
    }
    let title = spec.title.trim();
    if title.is_empty()
        || title.chars().count() > 160
        || title.chars().any(|ch| {
            ch.is_control() || matches!(ch, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
    {
        return Err("Pull request title must be 1-160 printable characters".into());
    }
    Ok(())
}

fn account_ok(value: &str) -> bool {
    (1..=39).contains(&value.len())
        && !value.starts_with('-')
        && !value.ends_with('-')
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
}

fn remote_ok(value: &str) -> bool {
    (1..=80).contains(&value.len())
        && !value.starts_with('-')
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
}

fn branch_ok(value: &str) -> bool {
    (1..=120).contains(&value.len())
        && !value.starts_with('-')
        && !value.ends_with('/')
        && !value.ends_with('.')
        && !value.contains("..")
        && !value.contains("@{")
        && !value.ends_with(".lock")
        && value.split('/').all(|segment| {
            !segment.is_empty()
                && !segment.starts_with('.')
                && !segment.ends_with(".lock")
                && segment
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn publication_spec_is_bounded_and_does_not_relax_public_url_policy() {
        let good = Spec {
            repository: "owner/repo".into(),
            account: "owner".into(),
            base: "main".into(),
            branch: "x/run-node-deadbeef".into(),
            commit: "a".repeat(40),
            title: "Fix failing tests".into(),
        };
        assert!(validate_spec(&good).is_ok());
        assert!(crate::tools::safe_url("http://127.0.0.1:3000/").is_err());

        for bad in [
            Spec {
                repository: "../repo".into(),
                ..good.clone()
            },
            Spec {
                account: "--help".into(),
                ..good.clone()
            },
            Spec {
                base: "../main".into(),
                ..good.clone()
            },
            Spec {
                branch: "-f".into(),
                ..good.clone()
            },
            Spec {
                branch: "refs/heads/x.lock".into(),
                ..good.clone()
            },
            Spec {
                title: "bad\ntitle".into(),
                ..good.clone()
            },
        ] {
            assert!(validate_spec(&bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn write_commands_are_fixed_non_force_argv_with_generated_destination() {
        let spec = Spec {
            repository: "owner/repo".into(),
            account: "owner".into(),
            base: "main".into(),
            branch: "x/test-deadbeef".into(),
            commit: "a".repeat(40),
            title: "Fix tested behavior".into(),
        };
        let push = transport::push_args(&spec);
        assert!(
            push.windows(2)
                .any(|pair| pair == ["-c", "protocol.https.allow=always"])
        );
        assert!(
            push.windows(2)
                .any(|pair| pair == ["-c", "credential.helper=!gh auth git-credential"])
        );
        assert!(
            push.iter()
                .any(|arg| arg == "https://github.com/owner/repo.git")
        );
        assert_eq!(
            push.last().unwrap(),
            &format!("{}:refs/heads/x/test-deadbeef", "a".repeat(40))
        );
        assert!(!push.iter().any(|arg| arg.contains("force")));
        assert!(push.iter().any(|arg| arg == "--no-follow-tags"));
        assert!(push.iter().any(|arg| arg == "--recurse-submodules=no"));
        let pr = pr_args(&spec, "fixed body");
        assert_eq!(
            pr[0..6],
            [
                "api",
                "--hostname",
                "github.com",
                "--method",
                "POST",
                "repos/owner/repo/pulls"
            ]
        );
        assert!(
            pr.windows(2)
                .any(|pair| pair == ["-f", "head=x/test-deadbeef"])
        );
        assert!(pr.windows(2).any(|pair| pair == ["-f", "base=main"]));
        assert!(!pr.iter().any(|arg| arg == "--merge" || arg == "--admin"));
    }

    #[test]
    fn pr_readback_binds_repository_branch_commit_base_and_author() {
        let spec = Spec {
            repository: "owner/repo".into(),
            account: "owner".into(),
            base: "main".into(),
            branch: "x/test-deadbeef".into(),
            commit: "a".repeat(40),
            title: "Fix tested behavior".into(),
        };
        let good = serde_json::json!({
            "number": 42, "html_url": "https://github.com/owner/repo/pull/42",
            "state": "open",
            "head": {"ref": spec.branch, "sha": spec.commit, "repo": spec.repository},
            "base": {"ref": spec.base, "repo": spec.repository},
            "author": spec.account,
        });
        assert_eq!(
            verify_pr(&serde_json::to_vec(&good).unwrap(), &spec)
                .unwrap()
                .number,
            42
        );
        for (path, bad) in [
            ("/head/repo", "other/repo"),
            ("/head/ref", "x/other"),
            ("/head/sha", "wrong"),
            ("/base/repo", "other/repo"),
            ("/base/ref", "other"),
            ("/author", "other"),
            ("/state", "closed"),
        ] {
            let mut changed = good.clone();
            *changed.pointer_mut(path).unwrap() = serde_json::json!(bad);
            assert!(
                verify_pr(&serde_json::to_vec(&changed).unwrap(), &spec).is_err(),
                "{path}"
            );
        }
    }

    #[test]
    fn exact_pr_url_parser_rejects_other_repositories_and_trailing_data() {
        assert_eq!(
            parse_pr_url("https://github.com/owner/repo/pull/42\n", "owner/repo")
                .unwrap()
                .1,
            42
        );
        assert!(parse_pr_url("https://github.com/other/repo/pull/42", "owner/repo").is_err());
        assert!(parse_pr_url("https://github.com/owner/repo/pull/42/files", "owner/repo").is_err());
        assert!(parse_pr_url("https://github.com/owner/repo/pull/0", "owner/repo").is_err());
    }
}
