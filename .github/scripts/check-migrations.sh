#!/usr/bin/env bash
# Refuses a change to a migration that is already on the base branch: .github/scripts/check-migrations.sh <base>
#
# Installed databases have run those files and never run them again. See docs/adr/0002-forward-only-migrations.md.
set -euo pipefail

base="${1:?Pass the commit or branch to compare with, such as origin/main}"

# Without renames, so that renaming a file counts as removing it: it would run a second time.
changed="$(git diff --no-renames --name-only --diff-filter=MDT "$base...HEAD" -- database/migrations)"
[ -n "$changed" ] || { echo "No existing migration is changed."; exit 0; }

reason="$(git log --format='%(trailers:key=Changes-migrations,valueonly)' "$base..HEAD" | sed '/^$/d')"
if [ -n "$reason" ]; then
    printf 'Existing migrations are changed on purpose: %s\n%s\n' "$reason" "$changed"
    exit 0
fi

while read -r file; do
    echo "::error file=$file::This migration is already on the base branch. Installed databases will not run it again, so put the change in a new file."
done <<<"$changed"
echo "If this leaves the schema exactly as it was, such as after a renamed type in the framework, end a commit message with: Changes-migrations: <why>"
exit 1
