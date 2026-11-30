"""Generators for reuse_coordinate_address: a staged coordinate-address block, a dead s32 local, and a later reset, with decoys."""
from decomprepair import reuse_coordinate_address as _m

HEADER = "typedef unsigned char u8; typedef unsigned short u16; typedef unsigned int u32; typedef signed int s32;"
HEADERS = [HEADER] * 12 + [HEADER + "\n#define n other", HEADER + "\n#define u16 short", HEADER + "\n#include <x.h>",
                           HEADER.replace("unsigned short u16", "volatile unsigned short u16"), HEADER.replace("signed int s32", "long s32"), ""]
FLAGS = ["-G0 -mips3 -mgp32 -mfp32 -O1"] * 12 + ["-mgp64", "-G0 -mgp32 -DME=other", "-mgp32 -mabi=64", "-mgp32 -mabi=32", "", None]

BLOCK = """    { u32 __repair_coord_offset{S}, __repair_coord_base{S}; u16 *__repair_coord_x{S}, *__repair_coord_y{S};
      __repair_coord_offset{S} = (u32)ME.index * 4; __repair_coord_base{S} = (u32)coords;
      do { __repair_coord_y{S} = (u16 *)(__repair_coord_base{S} + __repair_coord_offset{S}); } while (0); __repair_coord_x{S} = (u16 *)(__repair_coord_offset{S} + __repair_coord_base{S});
      draw(*__repair_coord_x{S}, __repair_coord_y{S}[1]); }
"""
SOURCE = """
typedef struct { u8 index; } Obj;
extern Obj objects[];
#define OBJ objects
#define ME OBJ[arg1 & 0xFFFF]
static void helper(void) {}
void f(s32 arg1) {
    s32 n;
@BLOCKS@    draw((n = ME.index, n));
    if (arg1) { n = arg1 + 1; show(n); }
}
"""
MUTATIONS = [
    ("show(n);", "show(&(n));"), ("show(n);", "show(&n);"), ("n = arg1 + 1;", "n = n + 1;"), ("draw((n = ME.index, n));", "draw(n);"),
    ("draw((n = ME.index, n));", "draw((n = OTHER.index, n));"), ("draw((n = ME.index, n));", ""), ("    s32 n;", "    s32 n; s32 k;"),
    ("    s32 n;", "    if (arg1) { s32 n; }"), ("#define OBJ objects", "#define OBJ objects\n#define OTHER OBJ[1]"), ("#define OBJ objects", "#define OBJ objects\n#define ME2(x) x"),
    ("draw(*__repair_coord_x", "draw(n + *__repair_coord_x"), ("    s32 n;", "    s32 n;\n    s32 m;"), ("show(n);", "while (arg1) { show(n); }"),
    ("if (arg1) {", "while (arg1) {"), ("__repair_coord_x,", "__repair_coord_x ,"), ("do { __repair_coord_y", "do { n = 0; __repair_coord_y"),
    ("(arg1) {", "(arg1) { goto out;"), ("draw((n =", "ME.index; draw((n ="),
]


def args(rng):
    kind = rng.random()
    if kind < .6:
        blocks = BLOCK.replace("{S}", "")
    elif kind < .8:
        blocks = BLOCK.replace("{S}", "_1") + BLOCK.replace("{S}", "_2")
    else:
        blocks = BLOCK.replace("{S}", "") + BLOCK.replace("{S}", "_1") + BLOCK.replace("{S}", "_2") + BLOCK.replace("{S}", "_3")
    src = SOURCE.replace("@BLOCKS@", blocks)
    for _ in range(rng.choice([0, 0, 0, 1, 1, 2])):
        old, new = rng.choice(MUTATIONS)
        src = src.replace(old, new, 1)
    flags = rng.choice(FLAGS)
    if isinstance(flags, str) and rng.random() < .5:
        flags = flags.split()
    return [src, "f" if rng.random() < .97 else "g", rng.choice(HEADERS), flags]


FUNCTIONS = {"reuse_coordinate_address.variants": args}
WRAPPERS = {"reuse_coordinate_address.variants": lambda s, n, h, f: _m.variants(s, n, h, f)}
