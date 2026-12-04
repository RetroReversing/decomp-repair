#!/bin/bash
# Merge an agent's branch (feat/rust-modules-<X> from ~/RR/dr-agent-<X>), regenerate mod.rs, build and run every differential test.
# usage: tools/merge_agent.sh X [cases]
set -u
X=$1; N=${2:-3000}
PY=/Users/alasdairmorrison/RR/decompdecomp-source/.venv/bin/python
cd "$(dirname "$0")/.."
PRE=$(git rev-parse HEAD)
git fetch -q ~/RR/dr-agent-$X feat/rust-modules-$X:feat/rust-modules-$X || exit 1
git merge --no-ff --no-edit feat/rust-modules-$X >/tmp/merge-$X.log 2>&1
if git status --short | grep -qE "^(UU|AA|DU|UD)"; then
  git checkout --ours rust/src/modules/mod.rs src/decomprepair/bin/rust-modules.txt 2>/dev/null
  conflicts=$(git status --short | grep -E "^(UU|AA|DU|UD)" | grep -v -e "rust/src/modules/mod.rs" -e "bin/rust-modules.txt")
  if [ -n "$conflicts" ]; then echo "UNRESOLVED CONFLICTS (merge left in progress; resolve, build, then commit): "; echo "$conflicts"; git merge --abort 2>/dev/null; echo "merge aborted: nothing was committed"; exit 2; fi
fi
$PY tools/register_modules.py >/dev/null
(cd rust && cargo build --offline --release 2>&1 | grep -E "^error" -A6 | head -20)
if grep -rIl --include=*.rs --include=*.py --include=*.sh "^<<<<<<< " rust/src tests tools src >/dev/null 2>&1; then echo "CONFLICT MARKERS in the tree: refusing to commit"; exit 3; fi
git add -A && git commit -qm "Merge feat/rust-modules-$X" 2>/dev/null
# Test the modules this branch added (FULL=1 re-runs everything: do that once per wave).
if [ "${FULL:-0}" = "1" ]; then
  $PY tests/module_diff.py $N 2>&1 | awk '/agree \(/{split($2,a,"/"); if (a[1]!=a[2]) print "DISAGREE", $0; n++; next} {print} END{print n, "module functions checked"}'
  $PY tests/module_diff_stateful.py $N 2>&1 | awk '/agree \(/{split($2,a,"/"); if (a[1]!=a[2]) print "DISAGREE", $0; n++; next} {print} END{print n, "stateful functions checked"}'
else
  total=0
  for g in $(git diff --name-only $PRE HEAD -- tests/modgen | sed 's#tests/modgen/##; s#\.py$##' | grep -v -E '^(__init__|common|.*common|.*_util|jcommon)$'); do
    $PY -W ignore tests/module_diff.py $N $g 2>&1 | awk '/agree \(/{split($2,a,"/"); if (a[1]!=a[2]) print "DISAGREE", $0; n++; next} !/Warning/ {print} END{print n+0}' | grep -v '^[0-9]*$' ; total=$((total+1))
  done
  echo "$total modules checked in this merge"
fi
