"""Generators for global_argument_address_stage (tests/module_diff.py): `v = first(x); second(0, gG, v, 1);` with gG an extern scalar."""
from . import common

GLOBS = ["gG", "gH", "D_80001000", "sCount"]
TYPES = ["s32", "u16", "unsigned int", "f32", "s8", "u8 *", "struct Foo", "int", "char"]


def statement(rng, glob):
    v = rng.choice(["v", "temp_v0", "res"])
    first = f"{rng.choice(['', '  ', '    '])}{v} = {rng.choice(['first', 'func_80001000', 'get'])}({rng.choice(['x', 'a, b', '', '0'])});\n"
    if rng.random() < .1:
        first = first.replace(";", "; ")
    args = [rng.choice(["0", "1", glob, v, "x", f"&{glob}", f"{glob}[1]", f"{glob}.f", f"p->{glob}", f"f({glob})", f"{glob}2"]) for _ in range(rng.randint(1, 4))]
    if rng.random() < .8:
        args.insert(rng.randint(0, len(args)), v)
    if rng.random() < .85:
        args.insert(rng.randint(0, len(args)), glob)
    callee = rng.choice(["second", "second", "put", "if", "while", "return", "global_address"])
    second = f"{rng.choice(['', '  ', '    '])}{callee}({', '.join(args)});{rng.choice(['', ' ', '  '])}\n"
    return first + second


def variants(rng):
    glob = rng.choice(GLOBS)
    body = ""
    for _ in range(rng.randint(1, 4)):
        body += statement(rng, glob if rng.random() < .85 else rng.choice(GLOBS))
        if rng.random() < .3:
            body += rng.choice(["  x = 1;\n", "  if (c) {\n", "  }\n", "// note\n", "global_address = 0;\n" if rng.random() < .05 else "\n"])
    decl = f"extern {rng.choice(TYPES)} {glob};\n" if rng.random() < .75 else ""
    src = f"{decl}void fn(void) {{\n  s32 v;\n{body}}}\n"
    if rng.random() < .1:
        src += common.c_text(rng, 3)
    header = rng.choice([None, "", f"extern {rng.choice(TYPES)} {rng.choice(GLOBS)};\n", f"extern u32 {glob};", "/* extern s32 gG; */"])
    return [src, rng.choice(["fn"] * 9 + ["zz"]), header]


FUNCTIONS = {"global_argument_address_stage.variants": variants}
