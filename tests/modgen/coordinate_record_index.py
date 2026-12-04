"""Generators for coordinate_record_index: paired coordinate reads plus a table read by the same record index."""
from decomprepair import coordinate_record_index as _m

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
typedef struct { u8 index; u8 rest[99]; } Obj;
typedef struct { u16 x; u16 y; } XY;
extern Obj objects[];
extern u16 coords[][2];
extern u16 table[];
#define OBJ objects
#define ME OBJ[arg1 & 0xFFFF]
static inline XY *pos(s32 i) { return &((XY *) coords)[i]; }
void f(s32 arg1, s32 x, s32 y) {
    draw(pos(ME.index)->x + x, pos(ME.index)->y + y, table[ME.index]);
}
"""
MUTATIONS = [
    ("u8 index;", "volatile u8 index;"), ("table[ME.index]", "effect()"), ("OBJ[arg1 & 0xFFFF]", "OBJ[arg1++]"), ("u16 y;", "s16 y;"),
    ("    draw(", "    arg1++;\n    draw("), ("    draw(", "    arg1 = 3;\n    draw("), ("    draw(", "    g(&arg1);\n    draw("), ("#define OBJ objects", "#define OBJ objects\n#undef OBJ"),
    ("arg1 & 0xFFFF", "arg1 & 65535"), ("arg1 & 0xFFFF", "arg1 & 0xFFFFF"), ("ME.index)->y", "ME.other)->y"), ("table[ME.index]", "table[ME.index] + table[ME.index]"),
    ("table[ME.index]", "ME.index"), ("extern u16 table[];", "extern u16 table[];\nextern u16 table[];"), ("Obj;", "Obj; /* c */"),
    ("#define ME", "#define OTHER ME\n#define ME"), ("ME.index)->x", "ME.index)->x * ME.index"), ("extern Obj objects[];", "extern Obj objects[];\n#define table other"),
    ("u8 rest[99];", "u8 rest[99]; u8 index2;"), ("void f(", "void g(void) {}\nvoid f("), ("(s32 arg1,", "(u16 arg1,"),
]
FUNCTIONS = {"coordinate_record_index.variants": lambda rng: pick(rng, SOURCE, MUTATIONS)}
WRAPPERS = {"coordinate_record_index.variants": lambda s, n, h, f: _m.variants(s, n, h, f)}
