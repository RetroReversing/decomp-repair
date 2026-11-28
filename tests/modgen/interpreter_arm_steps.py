"""Generators for interpreter_arm_steps (tests/module_diff.py): bodies holding each of the four arm shapes."""
from . import common


def accumulate(rng, ind):
    prod = f"(((s32) ({rng.choice(['x * y', '(x) * (y)', '((a + b)) * c', 'x*y', 'p[0] * q', '(x * y)'])})) >> {rng.choice(['8', 'K', '0x10'])})"
    head = rng.choice(["H", "g[1]", "(h + 2)", "*p"])
    expr = rng.choice([f"{head} + {prod}", f"{prod} + {head}", f"{prod} + {prod}", f"{head} - {prod}", f"{prod} +", f"+ {head}", f"{head} + {prod} "])
    return f"\n{ind}{rng.choice(['v', 'w'])} = {expr};"


def tail(rng, ind):
    r, k = rng.choice(["r", "res"]), rng.choice(["1", "k", "0"])
    k2 = k if rng.random() < .85 else "2"
    return (f"\n{ind}if (c) {{\n{ind}    z = 1;\n{ind}    {r} = {k};\n{ind}    break;\n{ind}}}\n{ind}{r} = {k2};\n{ind}break;")


def compare(rng, ind):
    a, b = rng.choice([("x", "y"), ("p", "q"), ("x", "x")])
    def arm(): return f"\n{ind}    {a} = {rng.choice(['T[1]', '5', '3'])};\n{ind}    {b} = {rng.choice(['T[' + a + ']', '7', '2', a + ' + 1', 'b'])};"
    aa = arm() if rng.random() < .9 else f"\n{ind}    {a} = 1;"
    return (f"\n{ind}if (c) {{{aa}\n{ind}    t = 2;\n{ind}}} else {{{arm()}\n{ind}}}\n{ind}if ({a} == {b}) {{\n{ind}    return {rng.choice(['1', 'ok'])};\n{ind}}}")


def preload(rng, ind):
    x, t = rng.choice([("x", "t"), ("v", "tmp")])
    ty = rng.choice(["s16", "u8", "s32", "u16"])
    g = rng.choice([f"*(({ty} *) (&D_80001000))", f"(*(({ty} *) (&D_80001000)))", "*(&D_8)", f"*(({ty} *) (&D_1))"])
    return f"\n{ind}{x} = {rng.choice(['a', 'b + c', 'a << 2'])} + {g};\n{ind}{t} = {x if rng.random() < .85 else 'z'};"


def cases(rng):
    ind = "    "
    kinds = [accumulate, tail, compare, preload]
    pieces = [rng.choice(kinds)(rng, ind) for _ in range(rng.randint(1, 4))]
    helper = ""
    if rng.random() < .5:
        helper = "static int h(int c)\n{" + compare(rng, ind) + "\n}\n"
        pieces = [p for p in pieces if rng.random() < .5]
    body = "".join(pieces)
    if rng.random() < .05:
        body += common.c_text(rng, 4)
    return [helper + "void f(s32 c)\n{" + body + "\n}\n", rng.choice(["f"] * 19 + ["zz"])]


FUNCTIONS = {"interpreter_arm_steps.variants": cases}
