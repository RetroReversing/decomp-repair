#!/bin/bash
# Merge an agent's branch (feat/rust-modules-<X> from ~/RR/dr-agent-<X>), regenerate mod.rs, build and run every differential test.
# usage: tools/merge_agent.sh X [cases]
set -u
X=$1; N=${2:-3000}
PY=/Users/alasdairmorrison/RR/decompdecomp-source/.venv/bin/python
cd "$(dirname "$0")/.."
git fetch -q ~/RR/dr-agent-$X feat/rust-modules-$X:feat/rust-modules-$X || exit 1
git merge --no-ff --no-edit feat/rust-modules-$X >/tmp/merge-$X.log 2>&1
if git status --short | grep -qE "^(UU|AA|DU|UD)"; then
  git checkout --ours rust/src/modules/mod.rs 2>/dev/null
  conflicts=$(git status --short | grep -E "^(UU|AA|DU|UD)" | grep -v "rust/src/modules/mod.rs")
  if [ -n "$conflicts" ]; then echo "UNRESOLVED CONFLICTS:"; echo "$conflicts"; exit 2; fi
fi
$PY tools/register_modules.py >/dev/null
(cd rust && cargo build --offline --release 2>&1 | grep -E "^error" -A6 | head -20)
git add -A && git commit -qm "Merge feat/rust-modules-$X" 2>/dev/null
$PY tests/module_diff.py $N 2>&1 | awk '/agree \(/{split($2,a,"/"); if (a[1]!=a[2]) print "DISAGREE", $0; n++; next} {print} END{print n, "module functions checked"}'
$PY tests/module_diff_stateful.py $N 2>&1 | awk '/agree \(/{split($2,a,"/"); if (a[1]!=a[2]) print "DISAGREE", $0; n++; next} {print} END{print n, "stateful functions checked"}'
