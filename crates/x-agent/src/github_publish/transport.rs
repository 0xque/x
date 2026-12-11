//! Prepare a throwaway bare Git directory with read-only access to the reviewed
//! commit's objects. Never push using the coding checkout's remote, hooks,
//! URL rewrites, credential helpers, push refspecs, or inherited Git overrides.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use super::{Spec, capture, configure_gh_environment};

pub(super) struct IsolatedGit {
    _directory: tempfile::TempDir,
    repo: PathBuf,
    config: PathBuf,
}

fn git(config: &Path) -> Command {
    let mut command = Command::new("git");
    // The app's environment may contain Git routing/config/trace overrides.
    // Do not inherit them into a publication process.
    for (key, _) in std::env::vars_os() {
        if key
            .to_string_lossy()
            .to_ascii_uppercase()
            .starts_with("GIT_")
        {
            command.env_remove(key);
        }
    }
    command
        .env_remove("SSH_ASKPASS")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", config)
        .env("GIT_CONFIG_SYSTEM", config)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_NO_LAZY_FETCH", "1")
        .args([
            "--no-replace-objects",
            "-c",
            "core.hooksPath=",
            "-c",
            "core.fsmonitor=false",
        ]);
    configure_gh_environment(&mut command);
    command
}

impl IsolatedGit {
    pub(super) fn new(checkout: &Path, commit: &str) -> Result<Self, String> {
        if !crate::worktrees::valid_commit(commit) {
            return Err("Invalid immutable artifact commit".into());
        }
        let directory =
            tempfile::tempdir().map_err(|_| "Could not prepare private Git publication storage")?;
        let config = directory.path().join("empty-config");
        fs::write(&config, b"").map_err(|_| "Could not isolate Git configuration")?;
        let repo = directory.path().join("publication.git");

        let bytes = capture(
            git(&config).current_dir(checkout).args([
                "rev-parse",
                "--path-format=absolute",
                "--git-path",
                "objects",
            ]),
            "Could not resolve the reviewed Git object store",
        )?;
        let object_path = String::from_utf8(bytes)
            .map_err(|_| "The reviewed Git object store has an unsupported path")?;
        let object_path = object_path.trim_end_matches(['\r', '\n']);
        let objects = Path::new(object_path);
        if !objects.is_absolute() || !objects.is_dir() || object_path.chars().any(char::is_control)
        {
            return Err(
                "The reviewed Git object store is not an ordinary absolute directory".into(),
            );
        }

        let format = if commit.len() == 40 { "sha1" } else { "sha256" };
        capture(
            git(&config)
                .current_dir(directory.path())
                .args([
                    "init",
                    "--bare",
                    "--template=",
                    &format!("--object-format={format}"),
                ])
                .arg(&repo),
            "Could not initialize isolated Git publication storage",
        )?;
        fs::write(
            repo.join("objects/info/alternates"),
            format!("{object_path}\n"),
        )
        .map_err(|_| "Could not bind the reviewed Git object store")?;

        let isolated = Self {
            _directory: directory,
            repo,
            config,
        };
        let bytes = capture(
            isolated
                .command()
                .args(["rev-parse", "--verify", &format!("{commit}^{{commit}}")]),
            "The reviewed commit is not available in isolated publication storage",
        )?;
        if String::from_utf8_lossy(&bytes).trim() != commit {
            return Err("The reviewed commit changed during publication preparation".into());
        }
        Ok(isolated)
    }

    pub(super) fn command(&self) -> Command {
        let mut command = git(&self.config);
        command.current_dir(&self.repo);
        command
    }

    pub(super) fn push(&self, spec: &Spec) -> Result<(), String> {
        capture(
            self.command().args(push_args(spec)),
            "GitHub branch push failed or timed out; the reviewed branch may exist. No PR creation was attempted",
        )?;
        Ok(())
    }
}

pub(super) fn push_args(spec: &Spec) -> Vec<String> {
    // Git runs its official, fixed gh credential helper; no user/model string
    // enters the helper command. Credentials stay inside Git and gh.
    [
        "-c",
        "protocol.allow=never",
        "-c",
        "protocol.https.allow=always",
        "-c",
        "http.sslVerify=true",
        "-c",
        "http.followRedirects=false",
        "-c",
        "credential.interactive=never",
        "-c",
        "credential.helper=",
        "-c",
        "credential.helper=!gh auth git-credential",
    ]
    .into_iter()
    .map(str::to_owned)
    .chain([
        "-c".into(),
        format!("credential.username={}", spec.account),
        "push".into(),
        "--porcelain".into(),
        "--no-follow-tags".into(),
        "--recurse-submodules=no".into(),
        "--no-verify".into(),
        "--".into(),
        format!("https://github.com/{}.git", spec.repository),
        format!("{}:refs/heads/{}", spec.commit, spec.branch),
    ])
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn isolated_git_reads_exact_commit_without_inheriting_project_push_config() {
        let temp = tempfile::tempdir().unwrap();
        let config = temp.path().join("empty");
        fs::write(&config, b"").unwrap();
        let repo = temp.path().join("source");
        fs::create_dir(&repo).unwrap();
        let run = |args: &[&str]| {
            capture(
                git(&config).current_dir(&repo).args(args),
                "fixture git command failed",
            )
            .unwrap()
        };
        run(&["init", "--template="]);
        fs::write(repo.join("hello.txt"), "reviewed\n").unwrap();
        run(&["add", "hello.txt"]);
        run(&[
            "-c",
            "user.name=X fixture",
            "-c",
            "user.email=x@invalid.test",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-m",
            "fixture",
        ]);
        let commit = String::from_utf8(run(&["rev-parse", "HEAD"]))
            .unwrap()
            .trim()
            .to_owned();
        run(&[
            "remote",
            "add",
            "origin",
            "https://github.com/owner/repo.git",
        ]);
        run(&[
            "config",
            "remote.origin.pushurl",
            "https://github.com/wrong/repo.git",
        ]);
        run(&[
            "config",
            "url.https://github.com/wrong/repo.git.insteadOf",
            "https://github.com/owner/repo.git",
        ]);
        let isolated = IsolatedGit::new(&repo, &commit).unwrap();
        let bytes = capture(
            isolated
                .command()
                .args(["show", &format!("{commit}:hello.txt")]),
            "fixture object read",
        )
        .unwrap();
        assert_eq!(bytes, b"reviewed\n");
        let destination = capture(
            isolated.command().args([
                "ls-remote",
                "--get-url",
                "https://github.com/owner/repo.git",
            ]),
            "fixture effective URL",
        )
        .unwrap();
        assert_eq!(
            String::from_utf8_lossy(&destination).trim(),
            "https://github.com/owner/repo.git"
        );
        assert_eq!(
            String::from_utf8_lossy(&run(&["rev-parse", "HEAD"])).trim(),
            commit
        );
    }
}
