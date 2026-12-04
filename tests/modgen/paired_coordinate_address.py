"""Generators for paired_coordinate_address: two `pos(ME.index)->x/y` reads in a call, with the macro/record scaffolding."""
from decomprepair import paired_coordinate_address as _m

HEADER = "typedef unsigned char u8; typedef unsigned short u16; typedef unsigned int u32; typedef signed int s32;"
SOURCE = """
typedef struct { u8 index; } Obj;
typedef struct { u16 x; u16 y; } XY;
extern Obj objects[];
extern u16 coords[][2];
extern u16 *strings[];
#define OBJ objects
#define ME OBJ[arg1 & 0xFFFF]
static inline XY *pos(s32 i) { return &((XY *) coords)[i]; }
void f(s32 arg1, s32 x, s32 y) {
    draw(pos(ME.index)->x + x, pos(ME.index)->y + y, strings[0]);
}
"""

MUTATIONS = [
    ("u8 index;", "volatile u8 index;"), ("strings[0]", "effect()"), ("OBJ[arg1 & 0xFFFF]", "OBJ[arg1++]"), ("u16 y;", "s16 y;"),
    ("    draw(", "    u16 *coords;\n    draw("), ("    draw(", "    u16 other, *coords;\n    draw("), ("    draw(", "    XY *(*pos)(s32);\n    draw("),
    ("    draw(", "    u16 (*coords)[2];\n    draw("), ("    draw(", "    Obj objects[4];\n    draw("), ("#define OBJ objects", "#define OBJ objects\n#undef OBJ"),
    ("draw(pos", "draw(effect(), pos"), ("pos(ME.index)->x + x", "/* pos(ME.index)->x */ pos(ME.index)->x + x"),
    ("arg1 & 0xFFFF", "arg1 & 65535"), ("arg1 & 0xFFFF", "arg1 & 0xFFFFF"), ("ME.index)->y", "ME.other)->y"), ("->y + y", "->y + y + 1"),
    ("    draw(pos(ME.index)->x + x, pos(ME.index)->y + y, strings[0]);", "    draw(pos(ME.index)->x + x, pos(ME.index)->y + y, strings[0]);\n    draw(pos(ME.index)->x + x, pos(ME.index)->y + y, strings[0]);"),
    ("draw(", "if (x) draw("), ("void f(", "void g(void) {}\nvoid f("), ("extern u16 coords[][2];", "extern u16 coords[][2];\nextern u16 coords[][2];"),
    ("u16 x; u16 y;", "u16 x; u16 x;"), ("#define OBJ objects", "#define OBJ objects\n#define coords 1"), ("static inline", "static"),
]
HEADERS = [HEADER] * 8 + [HEADER + "\nextern volatile u16 *strings[];", HEADER + "\nextern volatile Obj objects[];", HEADER + "\n#define index other",
           HEADER + "\n#define arg1 evil", HEADER + "\n#define Obj OtherObj", HEADER + "\ntypedef volatile s32 VS;", HEADER + "\n#include <x.h>",
           HEADER + "\nextern volatile u16 coords[][2];", HEADER.replace("unsigned short u16", "volatile unsigned short u16"), ""]
FLAGS = ["-G0 -mips3 -mgp32 -mfp32 -O1"] * 10 + ["-mgp64", "-G0 -mgp32 -DME=other", "-mgp32 -mabi=64", "-mgp32 -mabi=32", "", None]


def args(rng):
    src = SOURCE
    for _ in range(rng.choice([0, 0, 0, 1, 1, 2])):
        old, new = rng.choice(MUTATIONS)
        src = src.replace(old, new, 1)
    flags = rng.choice(FLAGS)
    if isinstance(flags, str) and rng.random() < .5:
        flags = flags.split()
    return [src, "f" if rng.random() < .97 else "g", rng.choice(HEADERS), flags]


FUNCTIONS = {"paired_coordinate_address.variants": args}
