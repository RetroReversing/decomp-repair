"""Generators for cursor_lockstep_fold: the module's own test sources (lockstep, counter and byte-addressed cursors), mutated."""
from . import common

C = common.test_constants("cursor_lockstep_fold")
SOURCES = [(C["LOCKSTEP"], "f"), (C["COUNTER"], "g"), (C["BYTES"], "h")]
EDITS = [
    ("q += 3;", "q += 4;"), ("p += 3;", "p += 4;"), ("out += 3;", "out++;"), ("i += 1;", "i++;"), ("q[0]", "q[1]"),
    ("q[-1]", "q[back()]"), ("plus_two(out)", "out + 2"), ("q = p + 2;", "q = p + 0x2;"), ("return -1;", "return -0x1;"),
    ("return x + 2;", "return x + 4;"), ("q[i * 3]", "q[i * 3 + 1]"), ("(s32) (i * 3) - 1", "i * 3 - 2"),
    ("u8 *q;", "u8 *q = 0;"), ("i = 0;", "i = 1;"), ("break;", "continue;"), ("} while (i < n);", "} while (0);"),
    ("cursor += 6;", "cursor += 4;"), ("tri += 3;", "tri += 2;"), ("+ 0)", "+ 2)"), ("+ 2))->v", "+ 3))->v"),
    ("cursor = ((char *) tri) + 2;", "cursor = ((char *) tri) + 4;"), ("void *cursor;", "char *cursor;"),
    ("u16 *tri;", "u32 *tri;"), ("use(", "use(&q, "), ("q = ", "q = 0; q = "), ("do {", "if (n) {"),
    ("            out[0] = p[0];", "            out[0] = p[0] + *q;"), ("p[0]", "*p"), ("static u8 *plus_two", "static u8 *plus_two2"),
    ("    return x + 2;", "    return x - 2;"), ("(s32) ", ""), ("q[0] = p[2];", "use(out[0]); q[0] = p[2];"),
    ("out += 3;\n            q[0]", "q[0]"), ("tri = tris;", "tri = tris; i = 0;"),
]


def args(rng):
    src, name = rng.choice(SOURCES)
    src = common.mutate(rng, src, EDITS, rounds=(0, 0, 0, 1, 1, 2, 3))
    if rng.random() < 0.04:
        src = src.replace("}", "", 1)
    if rng.random() < 0.04:
        name = "other"
    return [src, name]


FUNCTIONS = {"cursor_lockstep_fold.variants": args}
