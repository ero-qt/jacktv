[private]
default:
    @{{ just_executable() }} --list --unsorted

# install the web packages
setup:
    npm --prefix web ci

# build the page and the program
build:
    npm --prefix web run build
    cargo build --release --package server

# build the page and the program with the license notices like a release, needs cargo-about
build-release:
    npm --prefix web run build
    cargo fetch --locked
    mkdir -p target
    node scripts/write-license-notices.mjs target/license-notices.txt
    JACKTV_LICENSE_NOTICES='{{ justfile_directory() }}/target/license-notices.txt' cargo build --locked --release --package server

# check the formatting, lints and types
check:
    cargo fmt --check
    cargo clippy --all-targets --locked -- --deny warnings
    npm --prefix web run check

# test the setup page, or the units on 1 system like debian_13
test system='':
    @{{ if system == '' { just_executable() + ' test-setup-page' } else { just_executable() + ' test-units ' + system } }}

[private]
test-setup-page:
    npm --prefix web test
    npm --prefix web run build
    cargo test --locked --release --package server

[private]
test-units system: build
    cargo test --locked --package deployment --test release --test {{ system }}
