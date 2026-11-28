"""Generators for call_pointer_dead_temp (tests/module_diff.py): an indirect call through a global pointer after a dead integer temp, mutated."""
from .common import mutate

POINTER = "extern s32 (*gAlloc)(s32, s32, s32);\n"
SOURCE = '''typedef unsigned int u32;
typedef int s32;
''' + POINTER + '''extern s32 gBuffer;
extern s32 gSize;

void setup(u32 *rate, s32 ms)
{
    s32 temp_v0;
    s32 temp_a2;
    s32 var_v0;
    u32 s;
    temp_v0 = *rate;
    temp_a2 = ms & 0xFFFF;
    if (temp_a2 != 0) {
        temp_a2 = ((u32) temp_v0 * temp_a2) / 1000;
        temp_v0 = (u32) temp_a2 / 192;
        var_v0 = temp_v0 * 192;
        s = var_v0 + 192;
        gSize = s;
        gBuffer = gAlloc(s * 2, 0, s);
    } else {
        gBuffer = 0;
    }
    var_v0 = 0;
    gSize += var_v0;
}
'''
EDITS = [
    ("gSize += var_v0;", "gSize += var_v0 + temp_a2;"), ("gSize += var_v0;", "gSize += var_v0 + temp_v0;"), (POINTER, "extern s32 gAlloc(s32, s32, s32);\n"), (POINTER, ""),
    (POINTER, POINTER + "extern void (*gHook)(void);\nextern u32 *(*gOther)(s32);\n"), ("gBuffer = gAlloc(", "gAlloc = gAlloc("), ("gBuffer = gAlloc(", "gBuffer = &gAlloc, gAlloc("),
    ("gBuffer = gAlloc(", "gBuffer = gAllocation("), ("gBuffer = gAlloc(s * 2, 0, s);", "gAlloc(s * 2, 0, s);"), ("u32 s;", "u32 *s;"), ("u32 s;", "volatile u32 s;"),
    ("s32 temp_v0;", "s32 temp_v0, w;"), ("s32 temp_v0;", "const s32 temp_v0;"), ("s32 temp_a2;", "u32 temp_a2;"), ("s32 var_v0;", "s32 *var_v0;"),
    ("temp_a2 = (", "temp_a2 = (volatile "), ("        gSize = s;\n", "        gSize = temp_v0;\n"), ("        gSize = s;\n", ""), ("    var_v0 = 0;\n", "    temp_v0 = 0;\n"),
    ("    var_v0 = 0;\n", "    temp_a2 = 0;\n"), ("    } else {", "    } else if (ms) {\n        gSize = 1;\n    } else {"), ("    if (temp_a2 != 0) {", "    while (temp_a2 != 0) {"),
    ("        s = var_v0 + 192;\n", "        s = var_v0 + 192;\n        gAlloc(1, 2, 3);\n"), ("gBuffer = 0;", "gBuffer = gAlloc(1, 2, 3);"),
    ("void setup", "static void setup"), ("(u32) temp_a2 / 192", "(u32) temp_a2 / 192 + gAlloc(1, 1, 1)"), ("        var_v0 = temp_v0 * 192;\n", "        var_v0 = temp_v0 * 192; temp_v0 = 0;\n"),
    ("temp_a2 = ms & 0xFFFF;", "temp_a2 = ms & 0xFFFF; /* gAlloc( */"), ("s * 2, 0, s", "s * 2, 0, s, temp_a2"),
]
HEADERS = ["", "", POINTER, "extern void (*cb)(int);\n", "static s32 (* gAlloc) (s32, s32, s32) ;\n"]


def args(rng):
    src = mutate(rng, SOURCE, EDITS, rounds=(0, 0, 1, 1, 2))
    return [src, rng.choice(["setup"] * 15 + ["g"]), rng.choice(HEADERS)]


FUNCTIONS = {"call_pointer_dead_temp.variants": args}
