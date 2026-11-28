"""Generators for compound_or_goto_ladder (tests/module_diff.py): `if ((a && b) || c) { ... }` chains."""
from . import common

CMPS = ["diff < 0", "diff >= -0x7FF", "diff > 0x800", "x->y == 3", "a != b", "n <= 4", "p->q < 2", "flag", "(a < b)", "f(a, b) > 1", "a <<= 1"]
OPS = ["&&", "||"]


def cond(rng):
    a, b, c = (rng.choice(CMPS) for _ in range(3))
    shape = rng.random()
    if shape < .7:
        return rng.choice([f"({a} && {b}) || {c}", f"(({a}) && ({b})) || ({c})", f"({a} && {b}) || ({c})", f"((({a} && {b}))) || {c}"])
    if shape < .8:
        return f"{a} || {b} || {c}"
    if shape < .85:
        return f"({a} && {b} && {c}) || {a}"
    if shape < .9:
        return f"({a} ? 1 : 0) || {c}"
    if shape < .95:
        return f"{a} || {c}"
    return f"({a} || {b}) && {c}"


def source(rng):
    out = ["void f(s32 diff) {"]
    for _ in range(rng.randint(1, 4)):
        body = rng.choice(["x = 1;", "y = 2;\n        z = 3;", "case 1: break;", "lbl: x = 4;", "static int q;", 'puts("a ? b");', "g(a ? b : c);"])
        head = f"if ({cond(rng)}) {{\n        {body}\n    }}"
        r = rng.random()
        if r < .25:
            head += " else {\n        h();\n    }"
        elif r < .35:
            head = "} else " + head if False else "else " + head
        elif r < .4:
            head = head.replace("{", "x;", 1) if False else head
        out.append("    " + head)
        if rng.random() < .1:
            out.append("ladder_body_1: ;")
        if rng.random() < .2:
            out.append(common.c_text(rng, 4))
    out.append("}")
    return "\n".join(out)


def variants(rng):
    return [source(rng), rng.choice(["f"] * 19 + ["g"])]


FUNCTIONS = {"compound_or_goto_ladder.variants": variants}
