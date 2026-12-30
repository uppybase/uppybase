#!/usr/bin/env bash
# Decides whether a tag may become a release: .github/scripts/check-release.sh v1.2.3
#
# Needs the full history and all tags. Prints what the rest of the release workflow has to know as
# key=value lines. Without a tag it only says what a rehearsal of this commit needs.
set -euo pipefail
cd "$(dirname "$0")/../.."

tag="${1:-}"
refuse() { echo "::error::$*" >&2; exit 1; }

crate="$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -n 1)"
# The stable release this commit builds on, which is the one people upgrade from.
previous="$(git describe --tags --abbrev=0 --match 'v*' --exclude '*-*' HEAD^)"
latest=false
notes=

if [ -n "$tag" ]; then
    version="${tag#v}"
    [ "$version" = "$crate" ] || refuse "Tag $tag does not match version $crate in Cargo.toml."

    branches="$(git branch --remotes --contains HEAD --list origin/main 'origin/release/*')"
    [ -n "$branches" ] || refuse "Tag $tag is on a commit that is not on main or a release branch. Merge it first."

    # A pre-release shows the notes of the version it leads to, when those are there already.
    [ ! -f "docs/releases/${version%%-*}.md" ] || notes="docs/releases/${version%%-*}.md"

    case "$version" in
        *-*) ;;
        *)
            [ -n "$notes" ] || refuse "docs/releases/$version.md is missing. Write the release notes before the release."
            # A fix for an older version must not take `latest` back from a newer one.
            highest="$(git tag --list 'v*' | grep -v -- - | sort -V | tail -n 1)"
            [ "$highest" != "$tag" ] || latest=true
            ;;
    esac
fi

printf 'version=%s\nprevious=%s\nlatest=%s\nnotes=%s\n' "$crate" "$previous" "$latest" "$notes"
