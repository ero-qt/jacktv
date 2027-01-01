use std::{fs, path::Path, process::Command};

use super::{Environment, Output, program::FAKE_CURL, repo_path};

pub const INSTALL_SCRIPT: &str = "/srv/install.sh";
const VERSION: &str = "1.2.3";

/// Folder that the fake `curl` downloads from instead of GitHub.
const RELEASES_DIR: &str = "/srv/releases";

const DOWNLOAD: &str = r#"
for argument in "$@"; do
    case "$previous" in
    --output) output=$argument ;;
    --proto) protocol=$argument ;;
    esac
    case "$argument" in
    --fail) fails=yes ;;
    --location) follows_redirects=yes ;;
    esac
    previous=$argument
done
release=${previous#https://github.com/ero-qt/jacktv/releases/download/}

if [ "$release" = "$previous" ]; then
    show_setup_page
    exit
fi

echo "$previous" >> /tmp/downloads
[ "$protocol" = =https ] || exit 1

# saves an empty file without `--location` because GitHub redirects every download
[ -n "$follows_redirects" ] || { : > "$output"; exit; }

cp "$releases_dir/$release" "$output" && exit
[ -z "$fails" ] || exit 22
echo 'Not Found' > "$output""#;

impl Environment {
    /// Saves a release for a fake `curl` and the release's `install.sh`. The program for each
    /// processor type is the script `program` with a last line like `# x86_64`.
    pub fn add_release(&self, program: &str) {
        let folder = tempfile::tempdir().unwrap();

        for processor in ["x86_64", "aarch64"] {
            let text = format!("#!/bin/sh\n{program}\n# {processor}\n");

            fs::write(folder.path().join(format!("jacktv-{processor}")), &text).unwrap();
            self.write_file(&release_file(processor), &text);
        }

        self.write_file(INSTALL_SCRIPT, &fill_install_script(folder.path()));
        self.replace_command(
            "curl",
            &format!(
                "releases_dir={RELEASES_DIR}\nshow_setup_page() {{\n{FAKE_CURL}\n}}\n{DOWNLOAD}"
            ),
        );
    }

    /// Pipes `install.sh` into `sh` without a terminal.
    pub fn run_install_script(&self, options: &str) -> Output {
        self.run(&format!("cat {INSTALL_SCRIPT} | sh -s -- {options}"))
    }
}

/// Returns the path of the program that the fake `curl` downloads for a processor type.
pub fn release_file(processor: &str) -> String {
    format!("{RELEASES_DIR}/{VERSION}/jacktv-{processor}")
}

// runs the script of the release workflow
fn fill_install_script(program_dir: &Path) -> String {
    let output = Command::new("sh")
        .args(["scripts/fill-install-script.sh", VERSION])
        .arg(program_dir)
        .current_dir(repo_path(""))
        .output()
        .expect("sh should start");
    assert!(
        output.status.success(),
        "can't fill in install.sh: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    String::from_utf8(output.stdout).unwrap()
}
