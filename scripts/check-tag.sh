#!/bin/sh

# Checks that a release tag fits the commit that is checked out.
# Usage: check-tag.sh <tag>

set -eu

tag=$1
version=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml)

if [ "$tag" != "$version" ]; then
    echo "error: the tag is '$tag', but the version in Cargo.toml is '$version'" >&2
    exit 1
fi

if ! git merge-base --is-ancestor HEAD origin/main; then
    echo "error: the commit of the tag '$tag' isn't on main" >&2
    exit 1
fi
