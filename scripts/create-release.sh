#!/bin/sh

# Creates the draft release of a tag, as a pre-release if the tag has a `-` like 1.0.0-beta.1.
# Usage: create-release.sh <tag> <folder with install.sh and the programs>

set -eu

tag=$1
release_dir=$2

case $tag in
*-*) is_pre_release=true ;;
*) is_pre_release=false ;;
esac

gh release create "$tag" --draft --verify-tag --generate-notes --prerelease="$is_pre_release" \
    "$release_dir/install.sh" "$release_dir/jacktv-x86_64" "$release_dir/jacktv-aarch64"
