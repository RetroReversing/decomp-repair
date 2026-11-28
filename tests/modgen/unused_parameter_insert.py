"""Generators for unused_parameter_insert (tests/module_diff.py): definitions with parameter lists."""
from . import common

PARAMS = [["s32 a", "s32 b", "f32 x", "f32 z"], ["void"], [], ["s32 a"], ["f32 x", "s32 y"], ["void (*cb)(int)", "s32 a"], ["s32 a", "..."], ["char *s", "u8 b"]]


def variants(rng):
    name = "func_80001234"
    ps = rng.choice(PARAMS)
    sep = rng.choice([", ", ",", " , ", ",\n    "])
    sig = sep.join(ps)
    if rng.random() < .1:
        sig = " " + sig + " "
    body = rng.choice(["    x = 1;", "    return a;", "    // c )\n    g(a);", ""])
    src = f"{rng.choice(['void', 's32', 'static void'])} {name}({sig}) {{\n{body}\n}}\n"
    if rng.random() < .2:
        src = f"void {name}(s32 q);\n" + src
    if rng.random() < .1:
        src += "s32 unused_parameter;\n"
    if rng.random() < .1:
        src = f"/* {name}(x) */\n" + src
    if rng.random() < .1:
        src += common.c_text(rng, 4)
    header = rng.choice(["", "typedef float f32;", "typedef int s32;", "f32 g;"])
    args = [src, name if rng.random() < .95 else "nothere"]
    if rng.random() < .8:
        args.append(header)
    return args


FUNCTIONS = {"unused_parameter_insert.variants": variants}
