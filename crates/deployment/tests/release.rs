use std::{
    env,
    fs::{self, Permissions},
    os::unix::fs::PermissionsExt,
    path::Path,
    process::{Command, Output},
};

use deployment::repo_path;
use tempfile::TempDir;

/// Creates a repository with version 1.2.3, where `main` was pushed.
fn create_repository() -> TempDir {
    let folder = tempfile::tempdir().unwrap();
    git(folder.path(), &["init", "--quiet"]);
    fs::write(
        folder.path().join("Cargo.toml"),
        "[workspace.package]\nversion = \"1.2.3\"\n\n\
         [workspace.dependencies]\ntokio = \"1.55.1\"\n",
    )
    .unwrap();
    git(folder.path(), &["add", "Cargo.toml"]);
    commit(folder.path());
    git(
        folder.path(),
        &["update-ref", "refs/remotes/origin/main", "HEAD"],
    );

    folder
}

fn commit(repository: &Path) {
    git(
        repository,
        &["commit", "--quiet", "--allow-empty", "--message", "test"],
    );
}

fn git(repository: &Path, arguments: &[&str]) {
    let output = Command::new("git")
        .args(["-c", "user.name=test", "-c", "user.email=test@example.com"])
        .args(arguments)
        .current_dir(repository)
        // ignores the settings of the computer because they can turn on signatures
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_SYSTEM", "/dev/null")
        .output()
        .expect("git should start");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn check_tag(repository: &Path, tag: &str) -> Output {
    Command::new("sh")
        .arg(fs::canonicalize(repo_path("scripts/check-tag.sh")).unwrap())
        .arg(tag)
        .current_dir(repository)
        .output()
        .expect("sh should start")
}

fn assert_rejected(output: &Output, error: &str) {
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(str::from_utf8(&output.stderr).unwrap(), error);
}

mod tag {
    use super::*;

    #[test]
    fn is_accepted_on_main() {
        let repository = create_repository();
        // moves `main` on because someone can push to it before the workflow runs
        commit(repository.path());
        git(
            repository.path(),
            &["update-ref", "refs/remotes/origin/main", "HEAD"],
        );
        git(
            repository.path(),
            &["checkout", "--quiet", "--detach", "HEAD~"],
        );

        let output = check_tag(repository.path(), "1.2.3");

        assert!(output.status.success(), "{output:?}");
    }

    #[test]
    fn needs_same_version() {
        let repository = create_repository();

        assert_rejected(
            &check_tag(repository.path(), "1.2.4"),
            "error: the tag is '1.2.4', but the version in Cargo.toml is '1.2.3'\n",
        );
    }

    #[test]
    fn needs_commit_on_main() {
        let repository = create_repository();
        commit(repository.path());

        assert_rejected(
            &check_tag(repository.path(), "1.2.3"),
            "error: the commit of the tag '1.2.3' isn't on main\n",
        );
    }
}

mod ci {
    use super::*;

    /// Runs the check with a fake `gh` that prints these runs.
    fn check_ci(repository: &Path, runs: &str) -> Output {
        let commands = tempfile::tempdir().unwrap();
        let gh = commands.path().join("gh");
        fs::write(
            &gh,
            format!(
                "#!/bin/sh\n\
                 commit=$(git rev-parse HEAD)\n\
                 case \"$*\" in\n\
                 'run list --workflow ci.yml --event push --commit '\"$commit \"*) printf '{runs}' ;;\n\
                 *) exit 1 ;;\n\
                 esac\n"
            ),
        )
        .unwrap();
        fs::set_permissions(&gh, Permissions::from_mode(0o755)).unwrap();
        let path = env::var("PATH").unwrap();

        Command::new("sh")
            .arg(fs::canonicalize(repo_path("scripts/check-ci.sh")).unwrap())
            .current_dir(repository)
            .env("PATH", format!("{}:{path}", commands.path().display()))
            .output()
            .expect("sh should start")
    }

    fn read_commit(repository: &Path) -> String {
        let output = Command::new("git")
            .args(["rev-parse", "HEAD"])
            .current_dir(repository)
            .output()
            .unwrap();

        String::from_utf8(output.stdout)
            .unwrap()
            .trim_end()
            .to_owned()
    }

    #[test]
    fn needs_only_one_success() {
        let repository = create_repository();

        // the push of the tag starts another run
        for runs in [
            "completed success\\n",
            "in_progress \\ncompleted success\\n",
        ] {
            let output = check_ci(repository.path(), runs);

            assert!(output.status.success(), "{output:?}");
        }
    }

    #[test]
    fn has_to_finish() {
        let repository = create_repository();
        let commit = read_commit(repository.path());

        for runs in ["in_progress \\n", "completed failure\\nqueued \\n"] {
            assert_rejected(
                &check_ci(repository.path(), runs),
                &format!(
                    "error: ci is still running for the commit '{commit}', run this job again when \
                     ci has finished\n"
                ),
            );
        }
    }

    #[test]
    fn has_to_succeed() {
        let repository = create_repository();
        let commit = read_commit(repository.path());

        for runs in ["", "completed failure\\ncompleted cancelled\\n"] {
            assert_rejected(
                &check_ci(repository.path(), runs),
                &format!("error: ci hasn't succeeded for the commit '{commit}'\n"),
            );
        }
    }
}

mod missing_program {
    use super::*;

    #[test]
    fn prints_no_install_script() {
        let folder = tempfile::tempdir().unwrap();
        fs::write(folder.path().join("jacktv-x86_64"), "program").unwrap();

        let output = Command::new("sh")
            .args(["scripts/fill-install-script.sh", "1.2.3"])
            .arg(folder.path())
            .current_dir(repo_path(""))
            .output()
            .expect("sh should start");

        assert!(!output.status.success());
        assert_eq!(str::from_utf8(&output.stdout).unwrap(), "");
    }
}
