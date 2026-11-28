"""Generators for flat_member_subscript (tests/module_diff.py): two-halfword tables read by member, sum subscript or ored offset."""
from .common import mutate

SOURCE = """typedef struct { u16 x, y; } Point;
extern Point table[];
extern s16 next;
void spawn(Point *out) {
    out->x = table[next].x;
    out->y = table[next].y;
}
"""
HEADER = "typedef struct { s32 a, b, c; } Trip;\nextern Trip trips[4];\n"
EDITS = [
    ("table[next].y", "words[next * 2 + 1]"), ("table[next].y", "words[next * 4 + 3]"), ("table[next].y", "words[next * 2 + 2]"), ("table[next].y", "words[i * 3 + 0]"),
    ("table[next].y", "*(u16 *)(((next * 4) | 2) + (s32)table)"), ("table[next].y", "*(u16 *)(((next) * 8 | 4) + (s32)table)"), ("table[next].y", "*(u16 *)(((next * 6) | 3) + (s32)table)"),
    ("table[next].y", "*(u16 *)((next * 4 | 1) + (s32)table)"), ("table[next].y", "table[next + 1].y"), ("table[next].y", "table[next++].y"),
    ("table[next].y", "table[(next + 1) * 2].y"), ("table[next].y", "table[f(next)].y"), ("table[next].y", "table[next].x"), ("table[next].y", "table[next].z"),
    ("out->y = table[next].y;", "if (next) out->y = table[0].x; else out->y = table[next].y;"), ("out->x = table[next].x;", ""),
    ("out->y = table[next].y;", "for (;;) out->y = table[next].y;"), ("out->y =", "case 3: out->y ="), ("out->y = table[next].y;", "out->y = trips[next].c;"),
    ("out->x = table[next].x;", "out->x = trips[next].b;"), ("extern Point table[];", "extern Point table[8];"), ("typedef struct { u16 x, y; }", "typedef struct { u16 x; s16 y; }"),
    ("typedef struct { u16 x, y; }", "typedef struct tag { u16 x, y, z; }"), ("typedef struct { u16 x, y; } Point;", "typedef struct { u8 x; } Point;"),
    ("    out->x", "    flat_index0 = 1;\n    out->x"), ("spawn(Point *out) {", "spawn(Point *out) {\n    int i;"),
]


def args(rng):
    src = mutate(rng, SOURCE, EDITS, rounds=(0, 1, 1, 1, 2, 3))
    header = rng.choice(["", "", HEADER, "typedef struct { u16 x, y; } Point;\nextern Point table[];\n"])
    return [src, rng.choice(["spawn"] * 15 + ["g"]), header]


FUNCTIONS = {"flat_member_subscript.variants": args}
