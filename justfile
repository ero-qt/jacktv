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
