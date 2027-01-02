use std::{
    env,
    fs::{self, Permissions},
    os::unix::fs::PermissionsExt,
    path::Path,
    process::{Command, Output},
};

use deployment::repo_path;
use tempfile::TempDir;

/// Creates a folder with a fake command for `PATH`.
fn create_command(name: &str, script: &str) -> TempDir {
    let folder = tempfile::tempdir().unwrap();
    add_command(&folder, name, script);

    folder
}

fn add_command(commands: &TempDir, name: &str, script: &str) {
    let command = commands.path().join(name);
    fs::write(&command, format!("#!/bin/sh\n{script}\n")).unwrap();
    fs::set_permissions(&command, Permissions::from_mode(0o755)).unwrap();
}

fn path_with(commands: &TempDir) -> String {
    format!(
        "{}:{}",
        commands.path().display(),
        env::var("PATH").unwrap()
    )
}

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

/// Creates a release with a fake `gh` and returns the arguments of `gh`.
fn create_release(tag: &str) -> String {
    let commands = create_command("gh", "echo \"$*\"");

    let output = Command::new("sh")
        .args(["scripts/create-release.sh", tag, "release"])
        .current_dir(repo_path(""))
        .env("PATH", path_with(&commands))
        .output()
        .expect("sh should start");
    assert!(output.status.success(), "{output:?}");

    String::from_utf8(output.stdout).unwrap()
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
        let commands = create_command(
            "gh",
            &format!(
                "commit=$(git rev-parse HEAD)\n\
                 case \"$*\" in\n\
                 'run list --workflow ci.yml --event push --commit '\"$commit \"*) printf '{runs}' ;;\n\
                 *) exit 1 ;;\n\
                 esac"
            ),
        );

        Command::new("sh")
            .arg(fs::canonicalize(repo_path("scripts/check-ci.sh")).unwrap())
            .current_dir(repository)
            .env("PATH", path_with(&commands))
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

mod normal_tag {
    use super::*;

    #[test]
    fn creates_normal_release() {
        assert_eq!(
            create_release("1.2.3"),
            "release create 1.2.3 --draft --verify-tag --generate-notes --prerelease=false \
             release/install.sh release/jacktv-x86_64 release/jacktv-aarch64\n"
        );
    }
}

mod pre_release_tag {
    use super::*;

    #[test]
    fn creates_pre_release() {
        assert_eq!(
            create_release("1.2.3-beta.1"),
            "release create 1.2.3-beta.1 --draft --verify-tag --generate-notes --prerelease=true \
             release/install.sh release/jacktv-x86_64 release/jacktv-aarch64\n"
        );
    }
}

mod license_notices {
    use super::*;

    const NO_PACKAGES: &str = r#"echo '{"licenses": []}'"#;

    /// Runs the script with a fake `cargo-about`.
    fn write_notices(cargo_about: &str, notices: &Path) -> Output {
        let commands = create_command("cargo-about", cargo_about);

        run_script(&repo_path(""), &commands, notices)
    }

    fn run_script(repository: &Path, commands: &TempDir, notices: &Path) -> Output {
        Command::new("node")
            .arg("scripts/write-license-notices.mjs")
            .arg(notices)
            .current_dir(repository)
            .env("PATH", path_with(commands))
            .output()
            .expect("node should start")
    }

    fn count(text: &str, part: &str) -> usize {
        text.matches(part).count()
    }

    #[test]
    fn cover_all_parts() {
        let folder = tempfile::tempdir().unwrap();
        let notices = folder.path().join("notices.txt");

        let output = write_notices(
            r#"cat << 'END'
{"licenses": [
    {"id": "MIT", "source_path": "LICENSE", "text": "Copyright Example\n\nFree to use.\n", "used_by": [{"crate": {"name": "example", "version": "1.0.0"}}]},
    {"id": "MIT", "source_path": "LICENSE", "text": "Copyright Example\nFree to  use.", "used_by": [{"crate": {"name": "example-macros", "version": "1.2.0"}}]}
]}
END"#,
            &notices,
        );

        assert!(output.status.success(), "{output:?}");
        let text = fs::read_to_string(&notices).unwrap();
        assert!(
            text.contains(
                "\nexample 1.0.0 (MIT)\nexample-macros 1.2.0 (MIT)\n\nCopyright Example\n\nFree to use.\n"
            ),
            "{text}"
        );
        assert_eq!(count(&text, "Copyright Example"), 1);
        for part in [
            "\nsvelte ",
            "\ntailwindcss ",
            "\nRust standard library ",
            "\naddr2line ",
            "\nhashbrown ",
            "Copyright The Rust Project Developers",
            "LLVM Exceptions to the Apache 2.0 License",
        ] {
            assert!(text.contains(part), "{part:?} is missing:\n{text}");
        }
        assert!(!text.contains("<year>"), "{text}");
    }

    #[test]
    fn need_cargo_about() {
        let folder = tempfile::tempdir().unwrap();
        let notices = folder.path().join("notices.txt");

        let output = write_notices("exit 1", &notices);

        assert!(!output.status.success());
        assert!(!notices.exists());
    }

    #[test]
    fn need_accepted_standard_library() {
        let repository = tempfile::tempdir().unwrap();
        let script = "scripts/write-license-notices.mjs";
        fs::create_dir(repository.path().join("scripts")).unwrap();
        fs::copy(repo_path(script), repository.path().join(script)).unwrap();
        fs::write(
            repository.path().join("about.toml"),
            "accepted = [\n  \"MIT\",\n]\n",
        )
        .unwrap();
        let commands = create_command("cargo-about", NO_PACKAGES);
        let notices = repository.path().join("notices.txt");

        let output = run_script(repository.path(), &commands, &notices);

        assert!(!output.status.success());
        let error = str::from_utf8(&output.stderr).unwrap();
        assert!(
            error.contains("the license 'Unicode-3.0' of 'Rust standard library ")
                && error.contains("isn't accepted in about.toml"),
            "{error}"
        );
        assert!(!notices.exists());
    }

    #[test]
    fn need_package_texts() {
        let folder = tempfile::tempdir().unwrap();
        let notices = folder.path().join("notices.txt");

        let output = write_notices(
            r#"cat << 'END'
{"licenses": [
    {"id": "MIT", "source_path": null, "text": "Copyright (c) <year> <copyright holders>", "used_by": [{"crate": {"name": "example", "version": "1.0.0"}}]}
]}
END"#,
            &notices,
        );

        assert!(!output.status.success());
        let error = str::from_utf8(&output.stderr).unwrap();
        assert!(
            error.contains("can't find the text of the license 'MIT' of 'example 1.0.0'"),
            "{error}"
        );
        assert!(!notices.exists());
    }

    #[test]
    fn need_standard_library() {
        let sysroot = tempfile::tempdir().unwrap();
        let docs = sysroot.path().join("share/doc/rust");
        fs::create_dir_all(&docs).unwrap();
        for page in ["COPYRIGHT-library.html", "COPYRIGHT.html"] {
            fs::write(docs.join(page), "<h1>Copyright notices</h1>").unwrap();
        }
        let commands = create_command("cargo-about", NO_PACKAGES);
        add_command(
            &commands,
            "rustc",
            &format!(
                "case \"$1\" in\n\
                 --print=sysroot) echo '{}' ;;\n\
                 --version) echo 'rustc 1.2.3 (0123456 2026-01-01)' ;;\n\
                 *) exit 1 ;;\n\
                 esac",
                sysroot.path().display()
            ),
        );
        let notices = sysroot.path().join("notices.txt");

        let output = run_script(&repo_path(""), &commands, &notices);

        assert!(!output.status.success());
        let error = str::from_utf8(&output.stderr).unwrap();
        assert!(
            error.contains("can't find the licenses of 'Rust standard library 1.2.3'"),
            "{error}"
        );
        assert!(!notices.exists());
    }
}
