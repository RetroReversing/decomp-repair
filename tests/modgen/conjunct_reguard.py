"""Generators for conjunct_reguard: `if (a && v < 0) { switch (v) { ... } }` shapes with perturbed conditions."""
CONDS = ["a && v < 0", "a && v >= 0", "x == 1 && (y || z) && v < 4", "a || v < 0", "a && v < 0 || b", "a ? v : 0", "a && f(v)",
         "a && v++", "a && w < 0", "a && (v < 0)", "a && b[v] > 1", "a && x.v < 2", "a && v = 1", "a && v == 2", "a && v != 3", "v < 0",
         "(a && v < 0)", "a && (b || c) && v <= 0"]


def args(rng):
    name = rng.choice(["f", "f", "f", "g"])
    out = []
    for _ in range(rng.choice([1, 1, 2, 3])):
        cond = rng.choice(CONDS)
        pre = rng.choice(["", " ", "\n    "])
        sw = rng.choice(["switch (v)", "switch ( v )", "switch (w)", "switch (v + 1)", "switch(v)"])
        body = rng.choice([" case 1: break; ", "\n case 0: x = 1; break;\n default: break;\n", " "])
        tail = rng.choice(["", "", " x = 2;"])
        out.append("    if (%s) {%s%s {%s}%s}\n" % (cond, pre, sw, body, tail))
    src = "void f(int a, int v) {\n" + "".join(out) + "}\n"
    if rng.random() < .05:
        src = src.replace("{", "{ // c\n", 1)
    return [src, name]


FUNCTIONS = {"conjunct_reguard.variants": args}
