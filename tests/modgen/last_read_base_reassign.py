"""Generators for last_read_base_reassign (tests/module_diff.py): m2c-shaped integer returns of two table reads off one base."""
from . import common

NAMES = ["func_80001234", "foo", "bar"]


def source(rng, name):
    ret_type = rng.choice(["s32", "u32", "int", "unsigned int", "u16", "void", "f32", "s32 *", "static s32", "unsigned long"])
    op = rng.choice(["-", "+", "|", "^", "&", "*", "-"])
    t = rng.choice(["temp", "base"])
    first = f"(*(u16 *)((s8 *)({t} + (idxA * 0x510)) + 0x418))"
    sec = rng.choice([f"(*(u16 *)((s8 *)({t} + (idxB * 0x510)) + 0x418))", f"*(u16 *)((s8 *)({t} + (idxB * 0x510)) + 0x418)",
                      f"({t} + 4)", f"({t} + foo(1))", f"({t} + (x = 2))", f"({t} + {t})", "(q + 8)", f"(({t} + 1) + ({t} + 2))", f"({t}++ + 1)"])
    ret = f"    return {first} {op} {sec};" if rng.random() < .85 else f"    return {sec} {op} {first};"
    decl = rng.choice([f"    s32 {t};", f"    u8 *{t};", f"    s32 *{t}, q;", f"    s32 {t}[4];", "", f"    s32 {t}2;"])
    pre = rng.choice([f"    temp2 = (u16 *)((s8 *)({t} + (idxA * 0x510)) + 0x418);", f"    x = {t} + 4;", "", f"    {t} = {t} + 1;"])
    after = rng.choice(["", "", f"    y = {t};", "    return 1;"])
    loop = rng.choice(["", "", "", "    while (x) { x--; }", "    goto out;"])
    cond = f"    if (x) {{\n{ret}\n    }}\n{after}" if rng.random() < .3 else f"{loop}\n{ret}\n{after}"
    pre_line = rng.choice(["", "", "#define A 1\n"]) if rng.random() < .1 else ""
    params = rng.choice(["s32 idxA, s32 idxB", "u16 idxA, u16 idxB, s32 *temp", "void"])
    stray = common.c_text(rng, 3) if rng.random() < .05 else ""
    return f"{pre_line}{ret_type} {name}({params}) {{\n{decl}\n{pre}\n{cond}\n{stray}\n}}\n"


def args(rng):
    name = rng.choice(NAMES)
    return [source(rng, name if rng.random() < .95 else "other"), name]


FUNCTIONS = {"last_read_base_reassign.variants": args}
