//! The default memory scope: inside a git repository, the project scope of
//! its `origin` remote (see [`memoire_memory::scope`]), so every clone of
//! the same repository, over SSH or HTTPS, on any machine, gets the same
//! scope.

use memoire_memory::scope::from_remote;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

fn origin(dir: &Path) -> Command {
    let mut git = super::helper("git");
    git.arg("-C")
        .arg(dir)
        .args(["remote", "get-url", "origin"])
        .stdin(Stdio::null())
        .stderr(Stdio::null());
    git
}

/// Host hooks have a short deadline. Kill and reap a stalled Git process
/// before it can consume the time reserved for the memory reads.
pub(super) fn hook_project_scope(dir: &Path) -> Option<String> {
    let mut child = origin(dir).stdout(Stdio::piped()).spawn().ok()?;
    let end = Instant::now() + Duration::from_secs(2);
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => break,
            Ok(Some(_)) => return None,
            Ok(None) if Instant::now() < end => std::thread::sleep(Duration::from_millis(5)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
    let bytes = child.wait_with_output().ok()?.stdout;
    from_remote(std::str::from_utf8(&bytes).ok()?.lines().next()?)
}

/// The project scope of the git repository that contains `dir`, from
/// `git remote get-url origin`; `None` when git is missing, `dir` is not in
/// a repository, it has no `origin`, or the URL has no project scope.
pub fn project_scope(dir: &Path) -> Option<String> {
    let output = origin(dir).output().ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8(output.stdout).ok()?;
    from_remote(text.lines().next()?)
}

/// Where `dir` is in the git checkout that contains it: its path from the
/// checkout's top level, without the `/` it ends with, empty at the top.
/// `None` when git is missing or `dir` is in no checkout.
pub fn path_in_checkout(dir: &Path) -> Option<String> {
    let output = super::helper("git")
        .arg("-C")
        .arg(dir)
        .args(["rev-parse", "--show-prefix"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8(output.stdout).ok()?;
    Some(
        text.lines()
            .next()
            .unwrap_or_default()
            .trim_end_matches('/')
            .to_owned(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    fn git(dir: &Path, args: &[&str]) {
        let status = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_SYSTEM", "/dev/null")
            .status()
            .expect("git runs");
        assert!(status.success(), "git {args:?} failed");
    }

    fn init(dir: &Path) {
        git(dir, &["-c", "init.defaultBranch=main", "init", "-q"]);
    }

    #[test]
    fn project_scope_reads_origin() {
        let dir = tempfile::tempdir().unwrap();
        init(dir.path());
        git(
            dir.path(),
            &["remote", "add", "origin", "git@github.com:Acme/Widgets.git"],
        );
        let expected = Some("project:github.com/acme/widgets".to_string());
        assert_eq!(project_scope(dir.path()), expected);

        let sub = dir.path().join("src/deep");
        std::fs::create_dir_all(&sub).unwrap();
        assert_eq!(project_scope(&sub), expected);
    }

    #[test]
    fn a_directory_knows_its_path_in_its_checkout() {
        let dir = tempfile::tempdir().unwrap();
        init(dir.path());
        assert_eq!(path_in_checkout(dir.path()).as_deref(), Some(""));
        let sub = dir.path().join("crates/memoire memory");
        std::fs::create_dir_all(&sub).unwrap();
        assert_eq!(
            path_in_checkout(&sub).as_deref(),
            Some("crates/memoire memory")
        );
        let plain = tempfile::tempdir().unwrap();
        assert_eq!(path_in_checkout(plain.path()), None);
        assert_eq!(path_in_checkout(&plain.path().join("missing")), None);
    }

    #[test]
    fn project_scope_is_none_without_origin_or_repository() {
        let no_remote = tempfile::tempdir().unwrap();
        init(no_remote.path());
        assert_eq!(project_scope(no_remote.path()), None);

        let plain = tempfile::tempdir().unwrap();
        assert_eq!(project_scope(plain.path()), None);

        assert_eq!(project_scope(&plain.path().join("missing")), None);
    }
}
