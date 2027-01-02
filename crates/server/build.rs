use std::{env, fs, path::Path};

const NOTICES_VARIABLE: &str = "JACKTV_LICENSE_NOTICES";

fn main() {
    println!("cargo::rerun-if-env-changed={NOTICES_VARIABLE}");

    // only a release has the notices because `cargo-about` has to collect them
    let notices = env::var(NOTICES_VARIABLE).map_or_else(
        |_| String::new(),
        |file| {
            println!("cargo::rerun-if-changed={file}");
            fs::read_to_string(&file)
                .unwrap_or_else(|error| panic!("can't read the license notices '{file}': {error}"))
        },
    );

    let out_dir = env::var("OUT_DIR").unwrap();
    fs::write(Path::new(&out_dir).join("license-notices.txt"), notices).unwrap();
}
