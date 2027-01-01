use std::{fs, path::Path};

use super::super::{CADDY, NETWORK, NETWORK_UNIT, PROGRAM, TESTED_UNITS};

fn read(name: &str) -> String {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../deploy");

    fs::read_to_string(folder.join(name)).unwrap()
}

/// Returns the files of `deploy/` that a unit reads: its own file and the files that it mounts.
fn find_files(unit: &str) -> Vec<String> {
    let unit_file = match unit.strip_suffix("-pod") {
        Some(pod) => format!("{pod}.pod"),
        None => format!("{unit}.container"),
    };
    let text = read(&unit_file);
    let mounted_files = text
        .lines()
        .filter_map(|line| line.strip_prefix("Volume=./")?.split(':').next())
        .map(str::to_owned);

    [unit_file].into_iter().chain(mounted_files).collect()
}

mod new_unit_file {
    use super::*;

    #[test]
    fn restarts_its_unit() {
        for (unit, files) in TESTED_UNITS {
            assert_eq!(find_files(unit), files, "{unit}");
        }
        assert_eq!(find_files(CADDY), ["jacktv-caddy.container", "Caddyfile"]);
    }

    #[test]
    fn has_known_unit() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../deploy");

        for entry in fs::read_dir(folder).unwrap() {
            let name = entry.unwrap().file_name().into_string().unwrap();
            let unit = match name.rsplit_once('.') {
                Some((name, "container")) => name.to_owned(),
                Some((name, kind @ ("pod" | "network"))) => format!("{name}-{kind}"),
                _ => continue,
            };

            assert!(
                [CADDY, NETWORK_UNIT].contains(&unit.as_str())
                    || TESTED_UNITS.iter().any(|(tested, _)| *tested == unit),
                "{name}"
            );
        }
    }
}

mod fixed_name {
    use super::*;

    #[test]
    fn matches_unit() {
        for (file, line) in [
            ("jacktv.network", format!("NetworkName={NETWORK}")),
            ("jacktv.service", format!("ExecStart={PROGRAM}")),
        ] {
            assert!(read(file).lines().any(|other| other == line), "{line}");
        }
    }
}
