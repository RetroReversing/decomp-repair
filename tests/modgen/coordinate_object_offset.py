"""Generators for coordinate_object_offset: the staged coordinate scope followed by two calls reading the same record byte."""
from decomprepair import coordinate_object_offset as _m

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
extern Obj objects[];
#define OBJ objects
#define ME OBJ[arg1 & 0xFFFF]
static void helper(void) {}
void f(s32 arg1) {
    { u32 __repair_coord_offset, __repair_coord_base; u16 *px, *py;
      __repair_coord_offset = (u32)ME.index * 4;
      __repair_coord_base = (u32)coords;
      do { px = (u16 *)(__repair_coord_offset + __repair_coord_base); } while (0);
      py = (u16 *)(__repair_coord_base + __repair_coord_offset);
      draw(*px, py[1]); }
    color();
    sprite(table[ME.index], table[ME.index]);
}
"""
MUTATIONS = [
    ("color();", "color(&arg1);"), ("color();", "arg1++; color();"), ("u8 index;", "volatile u8 index;"), ("OBJ[arg1 & 0xFFFF]", "OBJ[arg1++]"),
    ("sprite(table[ME.index], table[ME.index]);", "sprite(table[ME.index]);"), ("color();", "if (arg1) color();"), ("color();", "color(); other();"),
    ("color();", "color(arg1);"), ("    color();", "    u8 *objects;\n    color();"), ("    color();", "    Obj u8;\n    color();"), ("static void helper(void) {}", "#define color() 1"),
    ("__repair_coord_offset,", "__repair_coord_offset_2,"), ("(u32)ME.index * 4", "(u32)ME.index * 8"), ("sprite(", "sprite(ME.index, "),
    ("color();", "color(); other(ME.index);"), ("arg1 & 0xFFFF", "arg1 & 65535"), ("color();", "__repair_object_offset = 1; color();"),
    ("sprite(table[ME.index], table[ME.index]);", "sprite(table[ME.index], table[ME.index], ME.index);"), ("color();", "while (arg1) color();"),
    ("py[1]); }", "py[1]); }\n    { u32 __repair_coord_offset, __repair_coord_base; u16 *px, *py;\n      __repair_coord_offset = (u32)ME.index * 4; }"),
]
FUNCTIONS = {"coordinate_object_offset.variants": lambda rng: pick(rng, SOURCE, MUTATIONS)}
WRAPPERS = {"coordinate_object_offset.variants": lambda s, n, h, f: _m.variants(s, n, h, f)}
