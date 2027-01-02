use std::time::Duration;

use deployment::{
    ADMIN_NAME, ADMIN_PASSWORD, Environment, JACKUI_URL, PROGRAM_SOCKET, PROGRAM_URL, wait_until,
};

use super::IMAGE;

const MIB: u64 = 1 << 20;

mod apps {
    use super::*;

    #[test]
    fn have_memory_limits() {
        let environment = Environment::boot(&IMAGE);

        let output = environment.run_with_memory_limits(
            "systemctl start jacktv-jackett jacktv-jackui || exit
             for unit in vpn jackett postgres jackui; do
                 process=$(podman inspect --format '{{.State.Pid}}' jacktv-$unit)
                 if ! grep -q /jacktv-$unit.service/ /proc/$process/cgroup \
                     || ! grep -vx max system.slice/jacktv-$unit.service/memory.max; then
                     echo \"$unit isn't limited\" >&2
                     exit 1
                 fi
             done
             # systemd uses the limit of its root cgroup for 60% if the limit is below the RAM
             {
                 awk '/MemTotal/ { print $2 * 1024 }' /proc/meminfo
                 grep -vsx max memory.max
             } | sort -n | head -n 1",
        );

        assert_eq!(output.status, 0, "{}", output.stderr);
        let mib: Vec<u64> = output
            .stdout
            .lines()
            .map(|line| line.parse::<u64>().unwrap() / MIB)
            .collect();
        let [limits @ .., jackui_limit, memory] = mib.as_slice() else {
            panic!("{}", output.stdout);
        };
        assert_eq!(limits, [512, 512, 256]);
        // accepts a difference of 1 MiB because systemd rounds the limit
        assert!(
            jackui_limit.abs_diff(memory * 60 / 100) <= 1,
            "{}",
            output.stdout
        );
    }
}

mod login {
    use super::*;

    #[test]
    fn works_within_limit() {
        let environment = Environment::boot_with_program(&IMAGE);
        let _program = environment.start_public_page();
        // turns off swap for the unit because memory above the limit would go there
        environment.run_ok(
            "mkdir -p /etc/systemd/system/jacktv.service.d
             printf '[Service]\nMemorySwapMax=0\n' \
                 > /etc/systemd/system/jacktv.service.d/swap.conf",
        );

        let output = environment.run_with_memory_limits(&format!(
            "systemctl restart jacktv jacktv-caddy
             log_in() {{
                 curl -sS --retry 10 --retry-all-errors --retry-delay 1 \
                     --unix-socket {PROGRAM_SOCKET} -o /dev/null -w '%{{http_code}}\n' \
                     -H 'Content-Type: application/json' \
                     -d '{{\"name\":\"{ADMIN_NAME}\",\"password\":\"{ADMIN_PASSWORD}\"}}' \
                     {PROGRAM_URL}/api/login
             }}
             log_in
             # needs 320 MiB if the program hashes all 5 passwords at once
             for _ in 1 2 3 4 5; do log_in & done
             wait
             cat system.slice/jacktv.service/memory.max system.slice/jacktv-caddy.service/memory.max
             grep '^oom_kill ' system.slice/jacktv.service/memory.events"
        ));

        assert_eq!(
            output.stdout,
            format!("{}{1}\n{1}\noom_kill 0\n", "204\n".repeat(6), 256 * MIB),
            "{}",
            output.stderr
        );
    }
}

mod finished_download {
    use super::*;

    #[test]
    fn is_outside_of_cache() {
        let environment = Environment::start(&IMAGE);

        // adds a torrent whose file is in the cache already because the tests don't have peers
        environment.run_ok(&format!(
            r#"set -e
cd /tmp
printf film > film.mkv
piece=$(sha1sum film.mkv | cut -d ' ' -f 1)
{{
    printf 'd6:lengthi4e4:name8:film.mkv12:piece lengthi16384e6:pieces20:'
    printf $piece | perl -pe 's/../chr hex $&/ge'
    printf e
}} > info
hash=$(sha1sum info | cut -d ' ' -f 1)
{{ printf d4:info; cat info; printf e; }} > film.torrent
podman cp film.mkv jacktv-jackui:/data/streams/film.mkv
podman exec --user root jacktv-jackui chown jackui /data/streams/film.mkv

token=$(curl -fsS {JACKUI_URL}/api/auth/login -H 'Content-Type: application/json' \
    -d '{{"username":"admin","password":"{}"}}' | sed 's/.*"access[^"]*":"\([^"]*\)".*/\1/')
curl -fsS {JACKUI_URL}/api/stream/add-file -H "Authorization: Bearer $token" \
    -F file=@film.torrent
curl -fsS {JACKUI_URL}/api/downloads -H "Authorization: Bearer $token" \
    -H 'Content-Type: application/json' \
    -d "{{\"infoHash\":\"$hash\",\"magnet\":\"magnet:?xt=urn:btih:$hash\",\"name\":\"film.mkv\",\"fileIndex\":0}}""#,
            environment.admin_password
        ));

        wait_until("the download finishes", Duration::from_secs(60), || {
            let files =
                environment.run_ok("podman exec jacktv-jackui find /data -name film.mkv -type f");
            files == "/data/downloads/admin/film.mkv/film.mkv"
        });
    }
}
