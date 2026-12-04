"""Generators for shared_coordinate_index: two staged coordinate-pointer blocks around a measured draw call that reads a masked
record index, with unsafe-shape mutations and flag/header variants."""
from decomprepair import shared_coordinate_index as _m

HEADER = "typedef unsigned char u8; typedef unsigned short u16; typedef unsigned int u32; typedef signed int s32;"
HEADERS = [HEADER] * 14 + [HEADER + "\n#define draw other", HEADER + "\n#define u16 short", HEADER + "\n#include <x.h>",
                           HEADER.replace("signed int s32", "long s32"), ""]
FLAGS = ["-G0 -mips3 -mgp32 -mfp32 -O1"] * 14 + ["-mgp64", "-G0 -mgp32 -DME=other", "-mgp32 -mabi=64", "-mgp32 -mabi=32", "", None]

BLOCK = """      { u32 __repair_coord_offset{S}, __repair_coord_base{S}; u16 *__repair_coord_y{S};
        __repair_coord_offset{S} = (u32)ME.index * 4; __repair_coord_base{S} = (u32)coords;
        do { n = (s32)(__repair_coord_offset{S} + __repair_coord_base{S}); } while (0);
        __repair_coord_y{S} = (u16 *)(__repair_coord_base{S} + __repair_coord_offset{S});
        draw(*(u16 *)n, __repair_coord_y{S}[1]); }
"""
SOURCE = """
typedef struct { u8 index; } Obj;
extern Obj objects[];
#define OBJ objects
#define ME OBJ[arg1 & 0xFFFF]
s32 width(u16 *, s32);
static void helper(void) {}
void f(s32 arg1) {
    s32 n;
    if (arg1) {
@ONE@    }
    if (arg1) {
      draw_text(arg1, width(label, 15), coords[(n = ME.index, n)][1] + y, color, label);
    } else {
@TWO@    }
@THREE@}
"""
MUTATIONS = [
    ("s32 n;", "volatile s32 n;"), ("draw(*(u16 *)n, __repair_coord_y[1]);", "draw(&__repair_coord_y, __repair_coord_y[1]);"),
    (" + y, color,", " + side_effect(), color,"), ("width(label, 15)", "width(change(), 15)"), ("OBJ[arg1 & 0xFFFF]", "OBJ[arg1++]"),
    ("draw_text(", "while (arg1) draw_text("), ("width(label, 15)", "width(label, n)"), ("s32 width(u16 *, s32);", ""),
    ("(n = ME.index, n)", "(n = ME.other, n)"), ("[1] + y", "[1] + (n = ME.index, n)"), ("(u32)coords", "(u32)&coords"),
    ("do { n =", "do { m ="), ("#define OBJ objects", "#define OBJ objects\n#define ME2 1"), ("0xFFFF", "65535"), ("0xFFFF", "0xFF"),
    ("__repair_coord_y[1]); }", "__repair_coord_y[1]); n = 0; }"), ("draw_text(arg1,", "draw_text(arg1 = 2,"), ("color, label);", "color, label)"),
    ("typedef struct { u8 index; } Obj;", "typedef struct { u8 index; } Obj;\n#define draw2 draw"), ("if (arg1) {\n      draw_text", "while (arg1) {\n      draw_text"),
]


def args(rng):
    blocks = [BLOCK.replace("{S}", s) for s in ("", "_2", "_3")]
    if rng.random() < .1:
        blocks = [BLOCK.replace("{S}", s) for s in ("", "_1", "_2")]
    src = SOURCE.replace("@ONE@", blocks[0]).replace("@TWO@", blocks[1]).replace("@THREE@", blocks[2] if rng.random() < .25 else "")
    if rng.random() < .1:
        src = src.replace("@", "")
    for _ in range(rng.choice([0, 0, 0, 1, 1, 2])):
        old, new = rng.choice(MUTATIONS)
        src = src.replace(old, new, 1)
    flags = rng.choice(FLAGS)
    if isinstance(flags, str) and rng.random() < .5:
        flags = flags.split()
    return [src, "f" if rng.random() < .97 else "g", rng.choice(HEADERS), flags]


FUNCTIONS = {"shared_coordinate_index.variants": args}
WRAPPERS = {"shared_coordinate_index.variants": lambda s, n, h, f: _m.variants(s, n, h, f)}
