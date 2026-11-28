"""Generators for parameter_call_result (tests/module_diff.py)."""
from . import common

NAMES = ["func_80001000", "len", "f"]
TYPES = ["s32", "int", "u32", "unsigned int", "s16", "u8"]


def function(rng, name):
    t = rng.choice(TYPES)
    t2 = t if rng.random() < .85 else rng.choice(TYPES)
    params = f"{t} arg0, {t2} arg1" if rng.random() < .8 else f"{t} arg0, s32 arg1"
    decls = [f"{t} {v};" for v in ["var_s0", "var_s1", "temp"] if rng.random() < .85]
    lines = []
    for local in ["var_s0", "var_s1"]:
        if rng.random() < .8:
            callee = rng.choice(["absS32", "g", "sqrt"])
            arg = rng.choice(["arg0", "arg1", "arg0, arg1", "arg1, 0x10", "arg0, var_s0", f"{local}"])
            lines.append(f"{rng.choice(['', '', '', 'while (c) '])}{local} = {callee}({arg});")
    lines += [rng.choice(["x = var_s0 + var_s1;", "return var_s0;", "x = var_s1;", "x = var_s0;", "y = arg0;", "z = &arg1;", "while (n--) { var_s1 = 1; }", "goto end;", "q = temp;"]) for _ in range(rng.randint(0, 2))]
    if rng.random() < .15:
        lines.insert(0, rng.choice(["var_s0 = 0;", "var_s1 = 1;", "p = &var_s0;"]))
    return "s32 %s(%s) {\n  %s\n  %s\n}\n" % (name, params, "\n  ".join(decls), "\n  ".join(lines))


def variants(rng):
    name = rng.choice(NAMES)
    parts = [function(rng, n) for n in rng.sample(NAMES, rng.randint(1, 2))]
    if not any(f" {name}(" in p for p in parts):
        parts.append(function(rng, name))
    rng.shuffle(parts)
    return ["\n".join(parts), name]


FUNCTIONS = {"parameter_call_result.variants": variants}
