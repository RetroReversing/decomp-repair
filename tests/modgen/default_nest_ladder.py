"""Generators for default_nest_ladder (tests/module_diff.py): nests of `x = K; if (c) { x = K2; if (d) { x = y; } }` of random depth, with the module's refusals (non-constant defaults, tests naming the result, else arms, trailing statements)."""

CONDS = ["!(a)", "a", "!(a < 3)", "b >= 4", "!flag", "!(x_ok)", "(a == 1)", "!(a && b)", "a < 0", "a++", "x > 1", "p->f != 0", "!a", "c = 1", "(a) < b", "!( (a) )"]
VALUES = ["0", "-1", "5", "0x10", "(3)", "( -2 )", "7u", "y", "z + 1", "foo(1)", "x"]


def nest(rng, var, depth, ind):
    pad = " " * ind
    k = rng.choice(VALUES[:7] if rng.random() < .85 else VALUES)
    text = f"{pad}{var} = {k};\n"
    if depth == 0:
        return f"{pad}{var} = {rng.choice(VALUES)};\n"
    inner = nest(rng, var, depth - 1, ind + 4)
    tail = rng.choice(["", "", "", " else { z = 0; }", f"\n{pad}w = 1;"]) if rng.random() < .2 else ""
    extra = f"{pad}    q = 1;\n" if rng.random() < .1 else ""
    return f"{text}{pad}if ({rng.choice(CONDS)}) {{\n{inner}{extra}{pad}}}{tail}\n"


def args(rng):
    name = rng.choice(["f"] * 9 + ["Foo::bar"])
    var = rng.choice(["x", "ret", "v"])
    body = ""
    for _ in range(rng.randint(1, 2)):
        body += "    " + rng.choice(["", "a = 1;\n    ", "{\n    "]) if False else ""
        body += nest(rng, var, rng.randint(1, 4), 4)
        body += rng.choice(["", "    use(%s);\n" % var])
    src = f"s32 {name}(s32 a, s32 b) {{\n    s32 {var};\n{body}    return {var};\n}}\n"
    return [src, name if rng.random() < .95 else "g"]


FUNCTIONS = {"default_nest_ladder.variants": args}
