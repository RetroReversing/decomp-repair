"""Generators for shared_product_local (tests/module_diff.py)."""
from . import common

NAMES = ["func_80001000", "update", "f"]
FIELDS = ["f32 b", "*(f32 *)p", "((float *) q)[1]", "a", "g.z", "x == y", "*(f64 *)r", "((double *) q)[1]"]
FIELDS = FIELDS[:3] * 4 + FIELDS


def update(rng, fields=None):
    lhs = rng.choice(fields or FIELDS)
    rhs = lhs if rng.random() < .9 else rng.choice(FIELDS)
    term = rng.choice(["tab[i] * 0.5f", "x * k", "x * k", "(f32) n * 2.0f"])
    ind = rng.choice(["  ", "    ", "", "\t"])
    return f"{ind}{lhs} = {rhs} + {term};" + rng.choice(["", " ", "\t"])


def function(rng, name):
    body = []
    kind = rng.choice([["f32 b", "*(f32 *)p"], ["((float *) q)[1]"], ["*(f64 *)r"], ["((double *) q)[1]"], ["*(f32 *)p", "x == y", "g.z"], FIELDS][:5] * 4 + [FIELDS])
    for _ in range(rng.randint(0, 5)):
        body.append(rng.choice([update(rng, kind)] * 5 + ["x = 1;", "if (c) { y = 1; }", "while (n) { }", "/* a = a + b * c; */"]))
    sep = rng.choice(["\n", "\n", "\r\n"])
    return "void %s(void) {%s%s%s}\n" % (name, sep, sep.join(body), sep)


def variants(rng):
    name = rng.choice(NAMES)
    parts = [function(rng, n) for n in rng.sample(NAMES, rng.randint(1, 3))]
    if rng.random() < .85 and not any(f' {name}(' in p for p in parts):
        parts.append(function(rng, name))
    if rng.random() < .1:
        parts = [common.c_text(rng, 6)]
    if rng.random() < .1:
        parts.append("int shared_product;")
    rng.shuffle(parts)
    return ["\n".join(parts), name]


FUNCTIONS = {"shared_product_local.variants": variants}
