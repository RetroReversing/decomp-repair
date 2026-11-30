"""Generators for narrow_coordinate_record: the module's own test source (record offset block inside a staged coordinate block), with mutations."""
from decomprepair import narrow_coordinate_record as _m

HEADER = "typedef unsigned char u8; typedef unsigned short u16; typedef unsigned int u32; typedef signed int s32;"
HEADERS = [HEADER] * 12 + [HEADER + "\n#define n other", HEADER + "\n#define u16 short", HEADER.replace("signed int s32", "long s32"), ""]
FLAGS = ["-G0 -mips3 -mgp32 -mfp32 -O1"] * 12 + ["-mgp64", "-mabi=64", "", None]
SOURCE = """
typedef struct { u8 index; } Obj;
extern Obj objects[];
#define OBJ objects
#define ME OBJ[arg1 & 0xFFFF]
static void helper(void) {}
void f(s32 arg1) {
    s32 n;
    { u32 __repair_coordinate_record_offset, __repair_coordinate_record_index;
      __repair_coordinate_record_index = arg1 & 0xFFFF;
      do { __repair_coordinate_record_offset = __repair_coordinate_record_index * sizeof(Obj); } while (0);
      { u32 __repair_coord_offset, __repair_coord_base; u16 *__repair_coord_x, *__repair_coord_y;
        __repair_coord_offset = (u32)ME.index * 4; __repair_coord_base = (u32)coords;
        do { __repair_coord_y = (u16 *)(__repair_coord_base + __repair_coord_offset); } while (0); __repair_coord_x = (u16 *)(__repair_coord_offset + __repair_coord_base);
        draw(*__repair_coord_x, __repair_coord_y[1], __repair_coordinate_record_offset); } }
    if (arg1) { n = arg1 + 1; show(n); }
}
"""
MUTATIONS = [
    ("draw(*__repair_coord_x,", "draw(__repair_coordinate_record_index, *__repair_coord_x,"), ("show(n);", "show(&n);"), ("0xFFFF;\n      do", "65535;\n      do"),
    ("arg1 & 0xFFFF;\n", "arg1 & 0x0FFFF;\n"), ("arg1 & 0xFFFF;\n", "arg1 & 0xFF;\n"), ("sizeof(Obj)", "sizeof ( Obj )"), ("while (0);\n      {", "while (1);\n      {"),
    ("n = arg1 + 1;", "n = n + 1;"), ("u32 __repair_coordinate_record_offset, __repair_coordinate_record_index;", "u32 __repair_coordinate_record_index, __repair_coordinate_record_offset;"),
    ("    s32 n;", "    s32 n; s32 k;"), ("if (arg1) {", "while (arg1) {"), ("sizeof(Obj)", "4"),
]


def args(rng):
    src = SOURCE
    for _ in range(rng.choice([0, 0, 0, 1, 1, 2])):
        old, new = rng.choice(MUTATIONS)
        src = src.replace(old, new, 1)
    flags = rng.choice(FLAGS)
    if isinstance(flags, str) and rng.random() < .5:
        flags = flags.split()
    return [src, "f" if rng.random() < .97 else "g", rng.choice(HEADERS), flags]


FUNCTIONS = {"narrow_coordinate_record.variants": args}
WRAPPERS = {"narrow_coordinate_record.variants": lambda s, n, h, f: _m.variants(s, n, h, f)}
