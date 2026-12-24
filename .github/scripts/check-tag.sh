#!/usr/bin/env bash
# A release is made only from a commit that is on main, under the name of the
# version in Cargo.toml. Run in a clone that has all of main.
#
#   check-tag.sh <tag> <version> [branch, default origin/main]
set -euo pipefail

tag="$1"
version="$2"
main="${3:-origin/main}"

if [[ "$tag" != "v${version}" ]]; then
  echo "::error::Tag ${tag} does not match version ${version} in Cargo.toml. Change the version first, then tag that commit."
  exit 1
fi
commit="$(git rev-parse --verify "refs/tags/${tag}^{commit}")"
git rev-parse --verify --quiet "${main}^{commit}" >/dev/null || {
  echo "::error::${main} is not here, so nobody can tell whether ${tag} is on it."
  exit 1
}
if ! git merge-base --is-ancestor "$commit" "$main"; then
  echo "::error::${tag} names commit ${commit}, which is not on ${main}. Merge it first, then tag it."
  exit 1
fi
if [[ "$(git rev-parse HEAD)" != "$commit" ]]; then
  echo "::error::${tag} was moved to another commit since this run began."
  exit 1
fi
echo "${tag} is ${commit}, on ${main}"
