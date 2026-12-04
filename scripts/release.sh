#!/usr/bin/env bash
# Release decomprepair: bump the version, tag it and say what changed, once per batch of merged changes.
#
# Agents used to tag releases themselves and raced each other for the next number (a tag made locally was taken
# meanwhile, a bump landed on a pin that did not exist yet). The release workflow (.github/workflows/release.yml) now
# does it, on every merge to main and on a schedule: if main has commits since the last tag, it bumps the patch version
# in Cargo.toml and Cargo.lock, commits `Release decomprepair X.Y.Z: <what changed>`, pushes that commit and the tag
# together, and creates the GitHub release. Changes are merged to main with no bump and no tag.
#
#     release.sh plan                 print what would be released: the version, the notes, or nothing to release
#     release.sh release [--no-push]  do it (the workflow's step); with --no-push, commit and tag locally only
#
# With GITHUB_OUTPUT set, `plan` and `release` also write `version=` and (`release`) `tag=` and `notes_file=` for later
# steps. The pin in decompdecomp follows by its own workflow (library-pin.yml there). A manual release still works: a
# Cargo.toml version above the last tag is released as it is, with no extra bump.
# Bash, git and awk only: nothing has to be installed for it to run.
set -euo pipefail

VERSION_FILES="Cargo.toml Cargo.lock"
CRATE="decomprepair-core"
SUMMARY_CHARS=110
PUSH_ATTEMPTS=3
NOTES_PATH="${RELEASE_NOTES_PATH:-release-notes.md}"

die() { echo "$*" >&2; exit 1; }

# `-c user.name/user.email` for a commit or annotated tag when git has none configured (a CI runner, a test).
identity_args() {
  [ -n "$(git config user.name || true)" ] || printf '%s\0' -c "user.name=decomp-repair release"
  [ -n "$(git config user.email || true)" ] || printf '%s\0' -c "user.email=actions@users.noreply.github.com"
}
git_as() {
  local args=() a
  while IFS= read -r -d '' a; do args+=("$a"); done < <(identity_args)
  git ${args[@]+"${args[@]}"} "$@"
}

# The newest vX.Y.Z tag (numeric order), or nothing.
last_tag() {
  git tag --list 'v*' | grep -E '^v[0-9]+\.[0-9]+\.[0-9]+$' | sort -t. -k1.2,1n -k2,2n -k3,3n | tail -n 1 || true
}

# Subjects of the merged changes since $1 (may be empty), oldest first, one per line. A commit that touches only the
# version files is a release commit (this script's own), not a change; going by what a commit touches rather than its
# subject means a merged change titled "Release decomprepair ..." still counts.
unreleased() {
  local span=HEAD
  [ -z "$1" ] || span="$1..HEAD"
  git log --no-merges --reverse --format='%x1e%s' --name-only "$span" | awk -v vf="$VERSION_FILES" '
    BEGIN { RS = "\036"; n = split(vf, a, " "); for (i = 1; i <= n; i++) ok[a[i]] = 1 }
    {
      m = split($0, lines, "\n"); subject = lines[1]; only = 1
      for (i = 2; i <= m; i++) if (lines[i] != "" && !(lines[i] in ok)) only = 0
      if (subject != "" && !only) { sub(/[ \t]*\(#[0-9]+\)$/, "", subject); print subject }
    }'
}

# The version in Cargo.toml's [package] table.
manifest_version() {
  awk '/^\[/ { pkg = ($0 == "[package]") } pkg && /^version[ \t]*=/ { split($0, p, "\""); print p[2]; exit }' Cargo.toml
}

# The version Cargo.lock records for the crate (empty when it has no entry).
lock_version() {
  [ -f Cargo.lock ] || return 0
  awk -v crate="$CRATE" '
    $0 == "name = \"" crate "\"" { found = 1; next }
    found && /^version = / { split($0, p, "\""); print p[2]; exit }
    /^\[\[package\]\]/ { found = 0 }' Cargo.lock
}

# Succeeds when dotted version $1 is above $2.
version_gt() {
  awk -v a="$1" -v b="$2" 'BEGIN {
    na = split(a, x, "."); split(b, y, ".")
    for (i = 1; i <= na; i++) { if (x[i] + 0 > y[i] + 0) exit 0; if (x[i] + 0 < y[i] + 0) exit 1 }
    exit 1 }'
}

# The last tag's patch plus one, unless Cargo.toml already names a higher version (a manual release).
next_version() {
  local tag="$1" in_manifest="$2" major minor patch
  if [ -z "$tag" ]; then echo "$in_manifest"; return; fi
  if version_gt "$in_manifest" "${tag#v}"; then echo "$in_manifest"; return; fi
  IFS=. read -r major minor patch <<<"${tag#v}"
  echo "$major.$minor.$((patch + 1))"
}

# One line for the commit subject: the only change, or a count with each change's area (the text before its colon).
summary() {
  awk -v max="$SUMMARY_CHARS" '
    { s[NR] = $0 }
    END {
      if (NR == 1) { print s[1]; exit }
      text = NR " changes: "
      for (i = 1; i <= NR; i++) {
        k = index(substr(s[i], 1, 60), ":")
        piece = k ? substr(s[i], 1, index(s[i], ":") - 1) : substr(s[i], 1, 40)
        text = text (i > 1 ? "; " : "") piece
      }
      if (length(text) > max) { text = substr(text, 1, max - 1); sub(/[ \t]+$/, "", text); text = text "…" }
      print text
    }'
}

# Rewrite the crate's version in Cargo.toml ([package]) and Cargo.lock.
bump_files() {
  local version="$1"
  awk -v v="$version" '
    /^\[/ { pkg = ($0 == "[package]") }
    pkg && !done && /^version[ \t]*=/ { print "version = \"" v "\""; done = 1; next }
    { print }' Cargo.toml >Cargo.toml.new && mv Cargo.toml.new Cargo.toml
  if [ -f Cargo.lock ]; then
    awk -v v="$version" -v crate="$CRATE" '
      $0 == "name = \"" crate "\"" { found = 1; print; next }
      found && !done && /^version = / { print "version = \"" v "\""; done = 1; found = 0; next }
      /^\[\[package\]\]/ { found = 0 }
      { print }' Cargo.lock >Cargo.lock.new && mv Cargo.lock.new Cargo.lock
  fi
}

output() { # key=value ...
  [ -n "${GITHUB_OUTPUT:-}" ] || return 0
  printf '%s\n' "$@" >>"$GITHUB_OUTPUT"
}

bullets() { sed 's/^/- /'; }

# Sets PLAN_VERSION and PLAN_SUBJECTS (both empty when main has nothing new since the last tag).
plan() {
  local tag
  tag="$(last_tag)"
  PLAN_SUBJECTS="$(unreleased "$tag")"
  PLAN_VERSION=""
  [ -n "$PLAN_SUBJECTS" ] || return 0
  PLAN_VERSION="$(next_version "$tag" "$(manifest_version)")"
}

cmd_plan() {
  plan
  output "version=$PLAN_VERSION"
  if [ -n "$PLAN_VERSION" ]; then
    echo "would release $PLAN_VERSION:"
    printf '%s\n' "$PLAN_SUBJECTS" | bullets
  else
    echo "nothing to release"
  fi
}

cmd_release() {
  local push=1 remote=origin attempt version tag pushed
  [ "${1:-}" != "--no-push" ] || push=0
  for attempt in $(seq 1 "$PUSH_ATTEMPTS"); do
    plan
    if [ -z "$PLAN_VERSION" ]; then
      echo "nothing to release: main has no changes since the last tag"
      return 0
    fi
    version="$PLAN_VERSION"
    tag="v$version"
    [ -z "$(git tag --list "$tag")" ] || die "$tag exists but is not the newest tag; refusing to move a tag"
    if [ "$(manifest_version)" != "$version" ] || [ "$(lock_version)" != "$version" ]; then
      bump_files "$version"
      git add Cargo.toml
      [ ! -f Cargo.lock ] || git add Cargo.lock
      git_as commit -q -m "Release decomprepair $version: $(printf '%s\n' "$PLAN_SUBJECTS" | summary)

$(printf '%s\n' "$PLAN_SUBJECTS" | bullets)"
    fi
    git_as tag -a "$tag" -m "decomprepair $version"
    if [ "$push" = 0 ]; then break; fi
    if pushed="$(git push --atomic "$remote" HEAD:refs/heads/main "refs/tags/$tag" 2>&1)"; then break; fi
    # main moved while this ran (a merge landed): start again from the new main, with no local tag or release commit
    echo "push rejected (attempt $attempt): ${pushed: -200}"
    git tag -d "$tag" >/dev/null
    git fetch -q "$remote" main
    git reset -q --hard "$remote/main"
    if [ "$attempt" = "$PUSH_ATTEMPTS" ]; then
      die "could not push the release after several attempts: main kept moving; the next run retries"
    fi
  done
  { printf 'decomprepair %s\n\n' "$version"; printf '%s\n' "$PLAN_SUBJECTS" | bullets; } >"$NOTES_PATH"
  output "version=$version" "tag=$tag" "notes_file=$NOTES_PATH"
  echo "released $tag"
}

case "${1:-}" in
  plan) cmd_plan ;;
  release) shift; cmd_release "${1:-}" ;;
  *) die "usage: release.sh plan | release [--no-push]" ;;
esac
