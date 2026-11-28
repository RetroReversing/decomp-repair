"""Generators for returns_to_result_local (tests/module_diff.py): functions that return from every leaf of an if tree."""
from . import common

CONDS = ["a == b", "x > 3", "f(a) && g(b)", "(a & 1)", "p->x", "a < (b + 1)"]
VALUES = ["0", "1", "a", "x + 1", "f(a, (b))", "(u8) a", "p->x", "-1", "g(\"s;\")"]


def stmt(rng, depth):
    r = rng.random()
    if depth > 3 or r < .35:
        return rng.choice(["return {};", "return {};", "return {};", "return ({});", "return;", "return  {} ;"]).format(rng.choice(VALUES)) if rng.random() < .93 else rng.choice(["x = 1;", "foo();", "goto L;", "break;", "lbl: x = 2;", "return x;"])
    if r < .7:
        c = rng.choice(CONDS)
        a = stmt(rng, depth + 1)
        if rng.random() < .75:
            b = stmt(rng, depth + 1)
            return f"if ({c}) {a}" + rng.choice([" else ", "\n    else ", "else "]) + b
        return f"if ({c}) {a}"
    if r < .9:
        inner = [stmt(rng, depth + 1) for _ in range(rng.randint(0, 3))]
        return "{\n" + "\n".join("    " + i for i in inner) + "\n}"
    return rng.choice(["while (x) {}", "for (;;) { return 1; }", "switch (a) { case 1: return 2; }", "do { x++; } while (x);"])


def tree(rng, depth):
    """An if tree whose leaves all return (the shape the repair reads), with occasional spoilers."""
    if depth > 3 or (depth > 0 and rng.random() < .3):
        if rng.random() < .02:
            return rng.choice(["x = 1;", "foo();", "goto L;", "return;", "while (x) {}", "lbl: x = 2;"])
        return rng.choice(["return {};", "return {};", "return ({});", "return  {} ;"]).format(rng.choice(VALUES))
    c = rng.choice(CONDS)
    a, b = tree(rng, depth + 1), tree(rng, depth + 1)
    if rng.random() < .04:
        return f"if ({c}) {a}"
    if rng.random() < .25:
        a = "{\n        " + a + "\n    }"
    if rng.random() < .15:
        b = "{ " + b + " }"
    return f"if ({c}) {a}" + rng.choice([" else ", "\n    else ", "else "]) + b


def variants(rng):
    ret = rng.choice(["u8", "s32", "u32", "unsigned char", "int *", "static s32", "unsigned  int", "const char *"] * 3 + ["void", "float", "f32"])
    body = [tree(rng, 0)] if rng.random() < .7 else [stmt(rng, 0) for _ in range(rng.randint(1, 3))]
    if rng.random() < .15:
        body.insert(0, rng.choice(["x = 1;", "if (a) { b = 2; }", "s32 t;"]))
    name = "func_80001000"
    src = f"{ret} {name}(s32 a, s32 b) {{\n    " + "\n    ".join(body) + "\n}\n"
    if rng.random() < .1:
        src += common.c_text(rng, 3)
    if rng.random() < .03:
        src = src.replace("return", "__repair_result", 1)
    return [src, rng.choice([name] * 9 + ["zz"])]


FUNCTIONS = {"returns_to_result_local.variants": variants}
