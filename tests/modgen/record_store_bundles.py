"""Generator for record_store_bundles.variants: repeated adjacent `obj->field = value;` stores of the same declared record with the two fields in
varying order (sites >= 2 of one pair), with scalar, constant and non-scalar right-hand sides, macros, address-taken values and different records."""
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))

TYPEDEFS = "typedef int s32; typedef unsigned int u32; typedef short s16; typedef unsigned char u8; typedef unsigned short u16; typedef signed char s8;\n"
ARCHES = ["mips", "mips", "x86", "ppc", "arm", None]


def src(rng):
    fields = rng.choice([("s32", "s32", "s32"), ("s16", "u8", "s32"), ("s32", "float", "int"), ("s32", "s32", "s16")])
    h = f"typedef struct {{ {fields[0]} a; {fields[1]} b; {fields[2]} c; }} Rec;\ntypedef struct {{ s32 a; s32 b; }} Other;\n"
    nsites = rng.randint(1, 4)
    objs = rng.choice([["r"], ["r"], ["r", "p"], ["r", "o"]])
    lines = []
    for _ in range(nsites):
        o = rng.choice(objs)
        acc = "->" if o in ("r", "p") else "."
        pair = rng.choice([("a", "b"), ("a", "b"), ("b", "c"), ("a", "a")])
        if rng.random() < .5:
            pair = pair[::-1]
        rhs = lambda: rng.choice(["x", "y", "0", "5", "z", "x", "n", "w"])  # noqa: E731
        lines.append(f"{o}{acc}{pair[0]} = {rhs()};")
        if rng.random() < .1:
            lines.append(rng.choice(["foo(x);", "x = 1;"]))
        lines.append(f"{o}{acc}{pair[1]} = {rhs()};")
        if rng.random() < .3:
            lines.append(rng.choice(["foo(x);", "n++;", "{ ", "}", "bar(&y);"]))
    decl = ["    s32 x;", "    s32 y;", "    float z;", "    s16 w;", "    Other q;"]
    if rng.random() < .1:
        decl.append("    volatile s32 v;")
    sig = "void f(Rec *r, Rec *p, Other o, s32 n) {\n" if rng.random() < .85 else "void f(Rec *r, Other o, s32 n) {\n"
    s = sig + "\n".join(decl) + "\n" + "\n".join("    " + l for l in lines) + "\n}\n"
    return s, h


def args(rng):
    s, h = src(rng)
    h = (TYPEDEFS if rng.random() < .93 else "") + h
    h += rng.choice(["", "", "", "#define x 1\n", "#define foo(a) (a = 0)\n"])
    return [s, rng.choice(["f"] * 30 + ["nope"]), h, rng.choice(ARCHES)]


FUNCTIONS = {"record_store_bundles.variants": args}
