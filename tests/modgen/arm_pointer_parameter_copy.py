"""Generators for arm_pointer_parameter_copy (tests/module_diff.py): a pointer parameter tested by an if/else whose arms load through it."""
from . import common


def args(rng):
    name = rng.choice(["func_80001000", "f"])
    arg = rng.choice(["arg0", "obj"])
    kind = rng.choice(["void *", "s32 *", "struct Foo *", "const u8 *", "char **", "s32", "unsigned char *"])
    other = rng.choice(["", ", s32 arg1", ", void *arg2", ", s32 *p"])
    cond = rng.choice([f"{arg}->c0 != 0", f"{arg}->c0", f"*{arg}", f"{arg} == 0", "a > b", f"g({arg})"])
    then = rng.choice([f"x = {arg}->x84;", f"x = {arg}[1];", f"x = 1;", f"x = {arg}->a; y = {arg}->b;", f"{arg} = 0;", f"h(&{arg});", f"int q = {arg}->a;", f"unsigned q = 1;", f"x = {arg}->f;"])
    els = rng.choice([f"x = {arg}->x88;", f"x = {arg}[2];", "x = 2;", f"x = {arg}->c;", f"struct S s = 1;"])
    after = rng.choice([f"    f({arg}, x, 0x100);\n", "", f"    f(x);\n", f"    return {arg}->z;\n", f"    if (x) {{\n        k({arg});\n    }}\n"])
    pre = rng.choice(["", "    g();\n", f"    if (c) {{\n"])
    post = "    }\n" if pre.endswith("{\n") else ""
    elseif = rng.random() < .15
    chain = (f"    if ({cond}) {{\n        {then}\n    }} else {{\n        {els}\n    }}\n" if not elseif else
             f"    if (z) {{\n        k();\n    }} else if ({cond}) {{\n        {then}\n    }} else {{\n        {els}\n    }}\n")
    if rng.random() < .1:
        chain = chain.replace("} else {", "}\n    else {", 1)
    sig = f"s32 {name}({kind}{arg}{other})"
    src = f"{sig} {{\n    s32 x, y, a, b, c, z;\n{pre}{chain}{post}{after}}}\n"
    if rng.random() < .05:
        src = src.replace("s32 x, y", "s32 p, x, y", 1)
    return [src, name if rng.random() < .95 else "other"]


FUNCTIONS = {"arm_pointer_parameter_copy.variants": args}
