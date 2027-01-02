#!/bin/sh

# the release workflow fills in these values
version=
sha256_x86_64=
sha256_aarch64=

fail() {
    echo "error: $1" >&2
    exit 1
}

remove_folder() {
    [ -z "$folder" ] || rm -rf "$folder"
}

is_installed() {
    # only accepts a regular file with mode 755 that belongs to root
    [ "$(stat -c '%f %u:%g' "$program" 2> /dev/null)" = '81ed 0:0' ] &&
        echo "$sha256  $program" | sha256sum --check --status
}

cancel() {
    echo 'Canceled. Nothing was changed.' >&2
    exit 130
}

replace_program() {
    folder=
    trap remove_folder EXIT
    trap cancel INT
    trap 'exit 129' HUP
    trap 'exit 143' TERM

    # uses a folder next to the program because `mv` only replaces a file in 1 step on the same file
    # system
    folder=$(mktemp -d "$program.XXXXXX") ||
        fail "can't create a temporary folder in '${program%/*}'"
    download=$folder/jacktv
    url=$repository/releases/download/$version/jacktv-$processor

    echo "Downloading jacktv $version"
    curl --fail --location --proto '=https' --silent --show-error --output "$download" "$url" ||
        fail "can't download '$url'"
    echo "$sha256  $download" | sha256sum --check --status ||
        fail "the checksum of '$url' is wrong"
    chmod 755 "$download"

    # ignores signals while `mv` runs because Ctrl+C would otherwise print 'Canceled' when the program
    # is already replaced
    trap '' HUP INT TERM
    mv -fT "$download" "$program" || fail "can't replace '$program'"
    remove_folder
    trap - EXIT HUP INT TERM
}

main() {
    set -eu

    repository=https://github.com/ero-qt/jacktv
    program=/usr/local/bin/jacktv

    if [ -z "$version" ] || [ -z "$sha256_x86_64" ] || [ -z "$sha256_aarch64" ]; then
        fail "this script only works as part of a release, use '$repository/releases/latest/download/install.sh'"
    fi

    system=$(uname -s)
    [ "$system" = Linux ] || fail "jacktv needs Linux, got '$system'"

    processor=$(uname -m)
    case $processor in
    x86_64) sha256=$sha256_x86_64 ;;
    aarch64) sha256=$sha256_aarch64 ;;
    *) fail "jacktv needs an x86-64 or ARM64 processor, got '$processor'" ;;
    esac

    [ "$(id -u)" = 0 ] || fail "this script needs root, run it with 'sudo'"

    for command in curl sha256sum; do
        command -v "$command" > /dev/null || fail "this script needs the command '$command'"
    done

    # keeps the file because `jacktv install` restarts the VPN and the apps for a new file
    if is_installed; then
        echo "jacktv $version is already installed"
    else
        replace_program
    fi

    # keeps `jacktv` from reading the script, which is the standard input after `curl ... | sudo sh`
    exec "$program" install "$@" < /dev/null
}

# is in braces because `sh` would run `main` without its options if the download stopped after it
{ main "$@"; }
