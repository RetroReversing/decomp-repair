"""Generators for callee_contracts (tests/module_diff.py): type spellings, parameter lists, and caller declaration versus selected definition."""
from . import common

from decomprepair import callee_contracts

TYPES = ["int", "s32", "u32", "unsigned", "unsigned int", "signed char", "u8", "s8", "short", "short int", "u16", "s16", "float", "f32", "double", "f64", "void",
         "Foo", "Bar_t", "const int", "struct S", "volatile u8", "enum E", "unsigned long", "long", "char", "  s32 ", "unsigned   short", "int[2]", "restrict", "const", "Vec3f"]
NAMES = ["a", "b", "arg0", "count", "x_1", "p"]


def ctype(rng, plain=False):
    t = rng.choice(TYPES[:15] if plain else TYPES[:16] * 3 + TYPES)
    return t + rng.choice(["", "", "", "*", " *", "**", " * *", "*"])


def type_text(rng):
    return ctype(rng) if rng.random() < .85 else common.c_text(rng, 3)


def params(rng, named, plain=False):
    n = rng.randint(0, 4)
    if n == 0:
        return rng.choice(["", "void", " void ", ""])
    out = []
    for _ in range(n):
        t = ctype(rng, plain)
        if named or rng.random() < .3:
            out.append(t + rng.choice([" ", "", "  "]) + rng.choice(NAMES) if rng.random() < .92 else t)
        else:
            out.append(t)
    return ",".join(out) if rng.random() < .5 else ", ".join(out)


def type_name(rng):
    return [type_text(rng)]


def signature(rng):
    named = rng.random() < .5
    return [ctype(rng), params(rng, named), named]


def mismatch(rng):
    name = rng.choice(["foo", "func_80001000", "bar"] * 20 + ["1x", "a b", ""])
    plain = rng.random() < .75
    ret = ctype(rng, plain)
    ps = params(rng, True, plain)
    # the declaration mostly shares the definition's shape, with one change in a few
    dret, dps = (ret, ps) if rng.random() < .4 else (ctype(rng, plain) if rng.random() < .5 else ret, params(rng, False, plain) if rng.random() < .5 else ps)
    decl = f"{rng.choice(['', 'extern ', 'static '])}{dret} {name}({dps});"
    defn = f"{rng.choice(['', 'static ', 'extern '])}{ret} {name}({ps}) {{\n    return 0;\n}}"
    caller = decl + "\n" + (common.c_text(rng, 3) if rng.random() < .3 else "")
    if rng.random() < .1:
        caller += "\n" + decl
    if rng.random() < .05:
        caller = f"#define {name} 1\n" + caller
    if rng.random() < .05:
        defn = "/* x */ " + defn.replace("{", "{ /* y */", 1)
    if rng.random() < .05:
        defn += "\nint other(void) { return 1; }"
    return [caller, defn, name if rng.random() < .93 else "other"]


def message(rng):
    return [[rng.choice(["foo: caller s32(s32), selected definition u32(s32)", "x", ""]) for _ in range(rng.choice([0, 0, 1, 2, 3]))]]


WRAPPERS = {"callee_contracts.signature": lambda r, p, n: callee_contracts.signature(r, p, named=n)}
FUNCTIONS = {
    "callee_contracts.type_name": type_name,
    "callee_contracts.partial_type_name": type_name,
    "callee_contracts.signature": signature,
    "callee_contracts.mismatch": mismatch,
    "callee_contracts.message": message,
}
