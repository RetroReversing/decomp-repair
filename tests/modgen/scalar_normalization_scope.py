"""Generators for scalar_normalization_scope: `v = (v < 0) ? -v - w : v;` in many spellings (unary minus, `0 - v`, parentheses, hex
zero, newlines, other operators, chained comparisons), with spare same-type locals, scope, address-taken and directive variants."""

TYPES = ["int", "int", "s32", "s32", "signed int", "int", "u32", "s16"]
COND = ["{o} < 0", "({o} < 0)", "({o}) < (0)", "{o}<0", "{o} < 0x0", "{o} < 00", "{o} < 0u", "{o} <= 0", "{o} < 1", "0 > {o}", "{o} < 0 < 1",
        "{o} < 0.0", "{o} != 0", "({o} < 0)\n", "{o} <\n0"]
NEG = ["-{o} - {w}", "- {o} - {w}", "(-{o}) - {w}", "0 - {o} - {w}", "(0 - {o}) - {w}", "-({o}) - ({w})", "-{o} - {w}", "0x0 - {o} - {w}", "-{o} + {w}",
       "-{o} - {o}", "{o} - {w}", "-{w} - {o}", "-(-{o}) - {w}", "0 - ({o} - {w})", "-{o} - 1", "-{o} - {w} - 1", "(0) - ({o}) - ({w})", "-{o}\n- {w}", "-{o} -\n{w}"]
POS = ["{o}", "({o})", "{w}", "-{o}", "( {o} )", "{o} + 0", "(({o}))"]


def pick(rng, items):
    return rng.choice(items)


GOOD_COND = ["{o} < 0", "({o} < 0)", "({o}) < (0)", "{o}<0", "{o} < 0x0", "{o} < 00"]
GOOD_NEG = ["-{o} - {w}", "- {o} - {w}", "(-{o}) - {w}", "0 - {o} - {w}", "(0 - {o}) - {w}", "-({o}) - ({w})", "0x0 - {o} - {w}", "(0) - ({o}) - ({w})"]
GOOD_POS = ["{o}", "({o})", "( {o} )", "(({o}))"]


def weighted(rng, good, bad):
    return rng.choice(good) if rng.random() < .9 else rng.choice(bad)


def function(rng):
    t = pick(rng, TYPES)
    o, w = rng.sample(["a", "b", "c", "d"], 2)
    spare = [n for n in ["s1", "s2", "s3"] if rng.random() < .6]
    decls = f"{t} {o};\n{pick(rng, [t, t, t, t, t, t, 'u8'])} {w};\n" + "".join(f"{t if rng.random() < .85 else 'u8'} {s};\n" for s in spare)
    expr = f"({weighted(rng, GOOD_COND, COND).format(o=o)}) ? {weighted(rng, GOOD_NEG, NEG).format(o=o, w=w)} : {weighted(rng, GOOD_POS, POS).format(o=o, w=w)}"
    if rng.random() < .08:
        expr = f"({expr})"
    if rng.random() < .05:
        expr = expr.replace("?", "?:", 1)
    pre = pick(rng, ["", f"{o} = g();\n", f"{w} = g();\n{o} = h({w});\n", f"{o} = 1;\n", "if (x) {\n", ""])
    body = pre + f"{o} = {expr};\n"
    if pre.endswith("{\n"):
        body += "}\n"
    after = pick(rng, ["", f"use({o});\n", f"use({o}, {w});\n", "while (x) {\nuse(1);\n}\n"])
    return f"void f(int x) {{\n{decls}{body}{after}}}\n", [o, w, t]


HEADERS = ["", "", "", "", "#define K 3\n", "#define int s32\n", "#define a b\n", "#define s32 int\n", "typedef const int cint;\n", "typedef volatile int vint;\n",
           "#define L \\\n 1\n", "#define t 4\n", "# define unsigned u\n"]


def args(rng):
    src, _ = function(rng)
    if rng.random() < .03:
        src = src.replace("}", "", 1)
    header = pick(rng, HEADERS)
    return [src, "f" if rng.random() < .97 else "g", header]


FUNCTIONS = {"scalar_normalization_scope.variants": args}
