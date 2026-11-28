"""Generators for condition_table_anchor: back-to-back two-flag tests."""
from .wave5_l_common import wrap

NAMES = ["f", "func_80001234", "tests"]



def test(rng, a, b, p, q, swap):
    x, y = (b, a) if swap else (a, b)
    pp, qq = (q, p) if swap else (p, q)
    cond = "(%s %s 0) & (%s %s 0)" % (x, pp, y, qq)
    if rng.random() < .15:
        cond = "((unsigned) %s %s 0) & ((%s %s 0))" % (x, pp, y, qq)
    body = rng.choice(["foo();", "", "a = 1; b = 2;", "if (z) { z = 0; }"])
    tail = rng.choice(["", "", "", " else { bar(); }"])
    return "if (%s) {\n        %s\n    }%s" % (cond, body, tail)


def table(rng):
    a, b = rng.choice([("c1", "c2"), ("flag", "other")])
    rows = rng.sample([("==", "=="), ("==", "!="), ("!=", "=="), ("!=", "!=")], rng.randint(2, 4))
    sep = rng.choice(["\n    ", "\n    ", "\n\n    ", " /* c */ ", "\n    x = 1;\n    "])
    return sep.join(test(rng, a, b, p, q, rng.random() < .35) for p, q in rows)


def args(rng):
    name = rng.choice(NAMES)
    body = "    s8 c1;\n    s8 c2;\n    " + "\n    z++;\n    ".join(table(rng) for _ in range(rng.randint(1, 2))) + "\n"
    if rng.random() < .1:
        body = "    volatile int v;\n" + body
    if rng.random() < .15:
        body = body.replace("    if", "    {\n    if", 1) + "    }\n"
    return [wrap(rng, name if rng.random() < .96 else "other", body), name]


FUNCTIONS = {"condition_table_anchor.variants": args}
