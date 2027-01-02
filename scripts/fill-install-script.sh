#!/bin/sh

# Prints install.sh with the version and the checksums of a release.
# Usage: fill-install-script.sh <version> <folder with the programs>

set -eu

version=$1
program_dir=$2

sha256_x86_64=$(sha256sum < "$program_dir/jacktv-x86_64")
sha256_aarch64=$(sha256sum < "$program_dir/jacktv-aarch64")

sed \
    -e "s/^version=$/version=$version/" \
    -e "s/^sha256_x86_64=$/sha256_x86_64=${sha256_x86_64%% *}/" \
    -e "s/^sha256_aarch64=$/sha256_aarch64=${sha256_aarch64%% *}/" \
    install.sh
