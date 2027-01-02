#!/bin/sh

# Checks that the workflow `ci` has succeeded for the commit that is checked out.
# Usage: check-ci.sh

set -eu

commit=$(git rev-parse HEAD)
# only reads runs of pushes because a pull request from a fork can change the workflow
runs=$(gh run list --workflow ci.yml --event push --commit "$commit" \
    --json status,conclusion --jq '.[] | "\(.status) \(.conclusion)"')

# accepts 1 successful run because the push of the tag starts another run for the same commit
if echo "$runs" | grep -qx 'completed success'; then
    exit 0
fi

if echo "$runs" | grep -qv -e '^completed ' -e '^$'; then
    echo "error: ci is still running for the commit '$commit', run this job again when ci has finished" >&2
else
    echo "error: ci hasn't succeeded for the commit '$commit'" >&2
fi
exit 1
