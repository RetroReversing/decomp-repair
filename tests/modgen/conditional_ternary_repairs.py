"""Generators for conditional_ternary_repairs (tests/module_diff.py): `v = a; if (c) { v = b; } return v;` (or a store of v) in a function."""
from . import common

NAME = "func_80001234"
VARS = ["v", "temp_v0", "x"]
CONDS = ["x >= 0", "a < b", "!(a <= b)", "a == 0", "p && q", "v > 3", "x", "!x", "a != b", "(a + 1) > (b)", "!(v)", "f(x) < 2"]
INIT = ["x", "0", "-x", "g(1)", "y++", "*p", "a + b", "v", "'\\n'", "D_80001000"]
BODY = ["-x", "1", "b", "v + 1", "v", "0", "'\\\\'", "h(2)", "a"]


def one(rng):
    v = rng.choice(VARS)
    ind = rng.choice(["    ", "\t", "  "])
    tail = rng.choice([f"return {v};", f"return {v};", f"D_80002000 = {v};", f"r = {v};", f"{v} = {v};", "return 0;"])
    cond = rng.choice(CONDS)
    sp = rng.choice(["", " ", "  "])
    init = rng.choice(INIT)
    body = rng.choice(BODY)
    return v, f"{ind}{v}{sp}={sp}{init};{rng.choice(['', ' '])}\n{ind}if ({cond}) {{{rng.choice(['', ' '])}\n{ind}  {v} = {body};\n{ind}}}\n{ind}{tail}\n"


def variants(rng):
    decl, parts = "", []
    for _ in range(rng.choice([1, 1, 1, 2, 3])):
        v, text = one(rng)
        if rng.random() < .8:
            decl += f"    {rng.choice(['s32', 'int', 'unsigned int', 'f32'])} {v};\n"
        parts.append(text)
        if rng.random() < .3:
            parts.append(rng.choice(["    foo();\n", "    x = 1;\n"]))
    body = decl + "".join(parts)
    if rng.random() < .1:
        body = body.replace("{\n", "{ {\n", 1)
    head = rng.choice(["s32 %s(s32 x) {", "void %s(void) {", "s32 %s(s32 x)\n{"]) % NAME
    return [rng.choice(["", "", "int zz;\n"]) + head + "\n" + body + "}\n", NAME if rng.random() < .96 else "nope"]


FUNCTIONS = {"conditional_ternary_repairs.variants": variants}
