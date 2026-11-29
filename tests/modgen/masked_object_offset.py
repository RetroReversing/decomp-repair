"""Generators for masked_object_offset: `u32 __repair_object_offset = (arg & 0xFFFF) * sizeof(Obj);` scopes (test shape) with flags in
all spellings, headers that decline (volatile u32, defines of the names) and sources that decline."""
from . import common

GOOD = ["-G0 -mips3 -mgp32 -mfp32 -O1", ["-mgp32", "-O1"], ["-mgp32", "-mabi=32"], ["-mgp32", "-mabi=o32"], "-mgp32 -O2"]
FLAGS = ["-G0 -mips3 -mgp32 -mfp32 -O1", ["-mgp32", "-O1"], ["-mgp32", "-mabi=32"], ["-mgp32", "-mabi=o32"], ["-mgp32", "-mabi=64"], ["-mgp32", "-DX=1"],
         ["-mgp32", "-mgp64"], "-mgp64", ["-O2"], [None, "-mgp32"], ["-mgp32", "-DX=1", None], "-mgp32 -O2 @file", None, "", ["-mgp32", "-include", "x.h"]]
HEADERS = ["", "", "", "", "typedef volatile unsigned int u32;", "#define arg1 effect()", "#define Obj int", "#define u32 int", "#include <x.h>",
           "typedef struct { volatile int q; } u32;", None]
HEADERS = [h for h in HEADERS if h is None or h == ""] + [""] * 6 + HEADERS[4:]


def source(rng):
    arg = rng.choice(["arg1", "arg0", "idx"])
    mask = rng.choice(["0xFFFF", "0xFFFF", "0x0FFFF", "65535", "0XFFFF", "0x00FFFF", "0xFFFF", "0xFF"])
    rec = rng.choice(["Obj", "Obj", "Rec", "struct S"])
    sites = []
    for k in range(rng.randint(1, 3)):
        q = "volatile " if rng.random() < .03 else ""
        expr = rng.choice([f"({arg} & {mask})"] * 12 + [f"({arg}++ & {mask})", f"{arg}"])
        sites.append(f"    {{ {q}u32 __repair_object_offset = {expr} * sizeof({rec});\n      draw(((Obj *)((u8 *)objects + __repair_object_offset))->index); }}")
    pre = rng.choice([""] * 12 + ["#include \"x.h\"\n", "u32 __repair_masked_index;\n", "#define arg1 foo\n", "#if X\n#endif\n"])
    extra = common.c_text(rng, 3).replace("\n", " ") if rng.random() < .05 else ""
    return f"{pre}void {rng.choice(['f', 'f', 'f', 'g'])}(int {arg}) {{\n" + "\n".join(sites) + f"\n{extra}\n}}\n"


def args(rng):
    fn = rng.choice(["f"] * 12 + ["nope"])
    a = [source(rng), fn]
    r = rng.random()
    if r < .04:
        return a
    a.append(rng.choice(HEADERS))
    if r < .08:
        return a
    a.append(rng.choice(GOOD) if rng.random() < .6 else rng.choice(FLAGS))
    return a


FUNCTIONS = {"masked_object_offset.variants": args}
