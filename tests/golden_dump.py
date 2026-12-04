"""Records Python-verified cases as the golden corpus the pure-Rust tests replay (rust/tests/golden/).

The differential scripts (module_diff, module_diff_stateful, rust_diff, regex_diff) call `offer` at the point where they have
compared a Rust answer with the Python's. With GOLDEN_OUT=<folder> set, a few cases that agree are kept per function: some where
the repair fires, some where it does not, and the ones where Python raises (Rust must hand back, `ni`). Nothing is kept otherwise.
A corpus line is `<expected answer>TAB<the runner's input line>`; the tests send the input to the same dispatch and compare."""
import atexit
import collections
import os
from pathlib import Path

OUT = os.environ.get("GOLDEN_OUT")
MAX_CHARS = 24000
LIMITS = {
    "modules": {"fire": 6, "idle": 3, "raises": 2},
    "stateful": {"fire": 8, "idle": 4, "raises": 2},
    "kernels": {"fire": 5, "idle": 3, "raises": 0},
    "regex": {"fire": 2, "idle": 1, "raises": 0},
}
_kept = collections.defaultdict(lambda: collections.defaultdict(list))  # (group, file) -> (key, bucket) -> lines
_seen = collections.defaultdict(lambda: collections.defaultdict(int))


def firing(answer):
    """An answer that says the repair did something (not an empty list, none, zero or an empty string)."""
    return answer not in ("[]", "none", "i:0", "b:0", "0", "s:-", "u:", "", "ni", "(,)")


def offer(group, key, file, line, answer, bucket):
    """Keep one agreeing case, if its function (`key`) still has room in its bucket."""
    if not OUT or len(line) + len(answer) > MAX_CHARS or "\n" in line or "\n" in answer:
        return
    if _seen[(group, key)][bucket] >= LIMITS[group][bucket]:
        return
    _seen[(group, key)][bucket] += 1
    _kept[(group, file)][(key, bucket)].append(f"{answer}\t{line}")


def flush():
    if not OUT:
        return
    for (group, file), buckets in _kept.items():
        folder = Path(OUT) / group
        folder.mkdir(parents=True, exist_ok=True)
        rows = [row for _, rows in sorted(buckets.items()) for row in rows]
        (folder / f"{file}.tsv").write_text("\n".join(rows) + "\n", encoding="utf-8")


atexit.register(flush)
