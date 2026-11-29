"""Generators for reuse_measured_index: a draw call with a measured argument, a dead s32 local, and a coordinate table read."""
from decomprepair import reuse_measured_index as _m

HEADER = "typedef unsigned char u8; typedef unsigned short u16; typedef unsigned int u32; typedef signed int s32;"
HEADERS = [HEADER] * 10 + [HEADER + "\nextern volatile u16 *strings[];", HEADER + "\nextern volatile Obj objects[];", HEADER + "\n#define index other",
           HEADER + "\n#define arg1 evil", HEADER + "\n#define Obj OtherObj", HEADER + "\n#include <x.h>", HEADER + "\n#define u8 char",
           HEADER.replace("unsigned short u16", "volatile unsigned short u16"), HEADER.replace("unsigned char u8", "signed char u8"), ""]
FLAGS = ["-G0 -mips3 -mgp32 -mfp32 -O1"] * 10 + ["-mgp64", "-G0 -mgp32 -DME=other", "-mgp32 -mabi=64", "-mgp32 -mabi=32", "", None]


def pick(rng, base, mutations):
    src = base
    for _ in range(rng.choice([0, 0, 0, 1, 1, 2])):
        old, new = rng.choice(mutations)
        src = src.replace(old, new, 1)
    flags = rng.choice(FLAGS)
    if isinstance(flags, str) and rng.random() < .5:
        flags = flags.split()
    return [src, "f" if rng.random() < .97 else "g", rng.choice(HEADERS), flags]

SOURCE = """
typedef struct { u8 index; } Obj;
extern Obj objects[];
extern u16 coords[][2];
extern u16 *texts[];
s32 measure(u16 *, s32);
#define OBJ objects
#define ME OBJ[arg1 & 0xFFFF]
static void helper(void) {}
void f(s32 arg1, s32 y) {
    s32 n;
    draw(arg1, measure(texts[0], 15), coords[ME.index][1] + y, texts[0]);
    if (y) {
        n = y + 1;
        show(n);
    }
}
"""
MUTATIONS = [
    ("if (y) {", "show(n); if (y) {"), ("n = y + 1;", "n = n + 1;"), ("show(n);", "switch (y) { case 1: show(n); }"), ("show(n);", "show(&n);"),
    ("show(n);", "show(&(n));"), ("    s32 n;", "    if (y) { s32 n; }"), ("texts[0]);", "effect());"), ("u8 index;", "volatile u8 index;"),
    ("    draw(", "    while (y) { show(n); draw("), ("coords[ME.index][1] + y, texts[0]);", "coords[ME.index][1] + y, texts[0]); }"),
    ("    draw(", "    for (;;) { draw("), ("texts[0]);\n", "texts[0]); }\n"), ("    s32 n;", "    s32 n;\n    s32 m;"), ("n = y + 1;", "n = y + 1; m = 2;"),
    ("measure(texts[0], 15)", "measure(texts[0], y++)"), ("measure(texts[0], 15)", "measure(texts[0], helper2(1))"), ("s32 measure(u16 *, s32);", ""),
    ("#define OBJ objects", "#define OBJ objects\n#define n 3"), ("    s32 n;", "    s32 n; s32 k;"), ("n = y + 1;", "n = 1;\n        n = 2;"),
    ("[1] + y", "[1] + n"), ("show(n);", "show(n); n = 4;"), ("n = y + 1;", "if (y) { n = y + 1; }"), ("    draw(", "    draw(0, 0, 0, 0);\n    draw("),
    ("arg1 & 0xFFFF", "arg1 & 65535"), ("ME.index][1]", "ME.index][0]"), ("u8 index;", "u8 index, other;"), ("show(n);", "do { show(n); } while (y);"),
]
FUNCTIONS = {"reuse_measured_index.variants": lambda rng: pick(rng, SOURCE, MUTATIONS)}
WRAPPERS = {"reuse_measured_index.variants": lambda s, n, h, f: _m.variants(s, n, h, f)}
