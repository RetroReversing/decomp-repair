"""Generators for byte_test_index_split (tests/module_diff.py): m2c's sound-sequence interpreter case, a tested byte
and an index read from one command word, with the spoilers that stop each of the three steps."""
import random


def args(rng):
    w = rng.choice(["W", "W", "cmd"])
    shift = rng.choice(["8", "8", "0x8", "0x18", "24", "0x10", "7"])
    ishift = rng.choice(["0x10", "0x10", "16", "8"])
    x = rng.choice(["x", "x", "idx2"])
    o = rng.choice(["o", "o", "off"])
    decls = rng.choice(["    u32 x;\n    s32 o;\n", "    u32 x;\n", "", "    u8 flagged;\n    u32 x;\n    s32 o;\n"])
    decls = decls.replace("x;", x + ";").replace(" o;", " " + o + ";")
    brace = rng.choice(["{\n"] * 9 + ["{ \n", "{ int a;\n"])
    lead = rng.choice(["", "    switch (c) {\n    case 1:\n"])
    call = rng.choice([f"f(v, {x} & 0xFF, d);", f"f(v, {x} & 0xff, d);", "f(v, d);", f"f({x} & 0xFF);"])
    scale = rng.choice([f"{x} = {x} & 0x1F;\n        {o} = {x} * 2;"] * 8 + [f"{o} = {x} * 3;", f"{o} = {x} * 2;"])
    first = rng.choice([f"*((u16 *) (((char *) ({o} + v)) + 0x180)) = d;"] * 8 + [f"*((u16 *) (((char *) ({o} + v)) + 384)) = d;", f"*((u16 *) (((char *) (v + {o})) + 0x180)) = d;"])
    second = rng.choice([f"*((s16 *) (((char *) (&G)) + {o})) = d;"] * 8 + [f"*((s16 *) (((char *) (G)) + {o})) = d;"])
    brk = rng.choice(["break;"] * 8 + ["return;"])
    extra = rng.choice([f"{o} = 0;", "", "", ""]) if rng.random() < .1 else ""
    src = (f"void func_80001(u32 {w}, s16 *v, s16 d) {brace.replace('{', '{', 1)}{decls}{lead}"
           f"    {x} = ((u32) {w}) >> {ishift};\n"
           f"    if ((((u32) {w}) >> {shift}) & 0xFF) {{\n        {call}\n    }} else {{\n        {scale}\n"
           f"        if ({x} < 0x10U) {{\n            {first}\n        }}\n        {second}\n        {extra}\n        {brk}\n    }}\n}}\n")
    if rng.random() < .05:
        src += src.replace("func_80001", "func_80002")
    if rng.random() < .05:
        src = src.replace("W", "Z", 1)
    return [src, rng.choice(["func_80001"] * 9 + ["nothere"]), rng.choice(["", "", "int G;"])]


FUNCTIONS = {"byte_test_index_split.variants": args}
