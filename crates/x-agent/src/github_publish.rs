//! Explicit, owner-reviewed publication of one immutable X-owned coding artifact.
//!
//! No shell, merge, force-push, token reader or arbitrary API surface.

use std::path::Path;
use std::process::Command;
use std::time::Duration;

use serde::Serialize;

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
    fn publish(&self, checkout: &Path, remote: &str, spec: &Spec) -> Result<Published, String>;
}

pub struct GhPublisher;

fn capture(command: &mut Command, message: &'static str) -> Result<Vec<u8>, String> {
    let (ok, output) = crate::desktop::capture(command, NETWORK_LIMIT).map_err(|_| message)?;
    if !ok {
        return Err(message.into());
    }
    Ok(output)
}

fn gh() -> Command {
    let mut command = Command::new("gh");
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

fn push_args(remote: &str, spec: &Spec) -> Vec<String> {
    vec![
        "-c".into(),
        "core.hooksPath=/dev/null".into(),
        "-c".into(),
        "credential.interactive=never".into(),
        "push".into(),
        "--porcelain".into(),
        "--".into(),
        remote.into(),
        format!("{}:refs/heads/{}", spec.commit, spec.branch),
    ]
}

fn pr_args(spec: &Spec, body: &str) -> Vec<String> {
    vec![
        "pr".into(),
        "create".into(),
        "--repo".into(),
        format!("github.com/{}", spec.repository),
        "--base".into(),
        spec.base.clone(),
        "--head".into(),
        spec.branch.clone(),
        "--title".into(),
        spec.title.clone(),
        "--body".into(),
        body.into(),
    ]
}

impl Publisher for GhPublisher {
    fn publish(&self, checkout: &Path, remote: &str, spec: &Spec) -> Result<Published, String> {
        validate_spec(spec)?;
        if !remote_ok(remote) {
            return Err("The reviewed GitHub remote name is invalid".into());
        }
        account(&spec.account)?;

        let mut push = Command::new("git");
        push.current_dir(checkout).args(push_args(remote, spec));
        capture(
            &mut push,
            "GitHub branch push failed; no pull request was created",
        )?;

        let body = format!(
            "Created by X from an explicitly reviewed immutable coding artifact.\n\nCommit: {}\n\nX does not merge this pull request automatically.",
            spec.commit
        );
        let bytes = capture(
            gh().args(pr_args(spec, &body)),
            "The reviewed branch was pushed, but GitHub pull request creation failed",
        )?;
        let url =
            String::from_utf8(bytes).map_err(|_| "GitHub returned an invalid pull request URL")?;
        let (url, number) = parse_pr_url(&url, &spec.repository)?;

        let observed = crate::github_read::inspect(&spec.repository, number, &spec.account)
            .map_err(|error| {
                format!("The pull request was created, but verification failed: {error}")
            })?;
        if observed.url != url
            || observed.state != "OPEN"
            || observed.head_commit != spec.commit
            || observed.base != spec.base
        {
            return Err(
                "The pull request was created, but its observed identity does not match the reviewed publication"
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
}

pub fn validate_spec(spec: &Spec) -> Result<(), String> {
    if !crate::github_read::repository_ok(&spec.repository) {
        return Err("Enter an exact GitHub owner/repository".into());
    }
    if !account_ok(&spec.account) {
        return Err("Enter the exact GitHub account login".into());
    }
    if !branch_ok(&spec.base) || !branch_ok(&spec.branch) || spec.base == spec.branch {
        return Err("GitHub base and publication branch names are invalid or identical".into());
    }
    if !crate::worktrees::valid_commit(&spec.commit) {
        return Err("Publication requires one exact full artifact commit".into());
    }
    let title = spec.title.trim();
    if title.is_empty() || title.chars().count() > 160 || title.chars().any(char::is_control) {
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
        && !value.contains("..")
        && !value.contains("@{")
        && !value.ends_with(".lock")
        && value.split('/').all(|segment| {
            !segment.is_empty()
                && !matches!(segment, "." | "..")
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
        let push = push_args("origin", &spec);
        assert_eq!(
            push,
            [
                "-c",
                "core.hooksPath=/dev/null",
                "-c",
                "credential.interactive=never",
                "push",
                "--porcelain",
                "--",
                "origin",
                &format!("{}:refs/heads/x/test-deadbeef", "a".repeat(40)),
            ]
        );
        assert!(!push.iter().any(|arg| arg.contains("force")));
        assert!(
            !push
                .iter()
                .any(|arg| matches!(arg.as_str(), "sh" | "bash" | "zsh"))
        );
        let pr = pr_args(&spec, "fixed body");
        assert_eq!(
            pr[0..4],
            ["pr", "create", "--repo", "github.com/owner/repo"]
        );
        assert!(
            pr.windows(2)
                .any(|pair| pair == ["--head", "x/test-deadbeef"])
        );
        assert!(pr.windows(2).any(|pair| pair == ["--base", "main"]));
        assert!(!pr.iter().any(|arg| arg == "--merge" || arg == "--admin"));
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
