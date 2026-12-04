"""Generators for local_weight_ladder (tests/module_diff.py): small random functions of a few locals (plain and initialised
declarations, assignments, calls, steps, nested blocks, a stray asm) so the ranking, the declaration split and the pins all run, plus the
heap allocator of tests/test_local_weight_ladder.py now and then (its ladder has hundreds of children)."""
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))
from modgen.common import mutate, test_constants  # noqa: E402

SOURCE = test_constants("local_weight_ladder")["SOURCE"]
EDITS = [("u32 avail = block->size;", "u32 avail;\n            avail = block->size;"), ("            u8 *end = (u8 *)block + avail;\n", ""),
         ("avail = size + 12;", "avail = (size == 1) + 12;"), ("block = block->next;", "block = block->next; g(block);"), ("return 0;", "asm(\"nop\"); return 0;"),
         ("    HeapBlock *block = head;\n", "    HeapBlock *block = head;\n#define X 1\n"), ("used = gUsed;", "used = gUsed++;"), ("u32 used;", "const u32 used;")]
NAMES = ["a", "b", "c", "d"]


def small(rng):
    names = NAMES[:rng.randint(2, 4)]
    lines = []
    for n in names:
        kind = rng.random()
        t = rng.choice(["u32", "s32", "int", "u8 *", "Node *"])
        sep = "" if t.endswith("*") else " "
        if kind < .45:
            lines.append(f"    {t}{sep}{n};")
        elif kind < .85:
            lines.append(f"    {t}{sep}{n} = {rng.choice(['0', 'p', 'g(1)', 'q->next', '(u8 *)q + n'])};")
        elif kind < .92:
            lines.append(f"    {t}{sep}{n} = {rng.choice(['x == 1', 'x <= 2'])};")
        else:
            lines.append(f"    const {t}{sep}{n};")
    pool = names + ["n", "p"]
    for _ in range(rng.randint(2, 8)):
        x, y = rng.choice(names), rng.choice(pool)
        shape = rng.choice(["{x} = {y} + 1;", "{x} = g({y});", "g({x}, {y});", "{x}++;", "{x} += {y};", "{x} = {y};", "if ({x}) {{ {y} = 0; }}",
                            "{x} = {y} == 1;", "while ({x}) {{ g({y}); }}", "{x} = {y} ? 1 : 2;", "lab: {x} = 1;", "return {x};", "h();"])
        lines.append("    " + shape.format(x=x, y=y))
    if rng.random() < .05:
        lines.insert(rng.randint(0, len(lines)), '    asm("nop");')
    body = "\n".join(lines)
    if rng.random() < .3:
        body = "{\n" + body + "\n    }"
        body = "    " + body
    return f"s32 f(Node *p, u32 n) {{\n{body}\n}}\n"


def args(rng):
    if rng.random() < .03:
        src = mutate(rng, SOURCE, EDITS, rounds=(0, 1, 1, 2))
        return [src, "take"]
    return [small(rng), rng.choice(["f"] * 25 + ["nope"])]


FUNCTIONS = {"local_weight_ladder.variants": args}
