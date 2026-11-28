"""Generators for ternary_min_max_orientation: `(A > B) ? B : A` in a body and in `#define` lines."""
from . import common

OPERANDS = ["a", "lrs", "2047", "x->y", "(a + 1)", "arr[i]", "1.5f", "f32 q", "n", "((b))", "g.h", "0x10", "f(x)", "z++"]
OPS = [">", ">=", "<", "<="]


def ternary(rng):
    a, b = rng.choice(OPERANDS), rng.choice(OPERANDS)
    op = rng.choice(OPS)
    arms = (b, a) if rng.random() < .8 else (a, b)
    sp = rng.choice([" ", "", "  "])
    return f"({a} {op} {b}){sp}?{sp}{arms[0]} : {arms[1]}"


def source(rng):
    out = []
    if rng.random() < .5:
        out.append(f"#define MIN(a, b) {ternary(rng)}")
    if rng.random() < .2:
        out.append(f"#define CLAMP(v) \\\n    {ternary(rng)}")
    out.append("void f(void) {")
    for _ in range(rng.randint(1, 3)):
        stmt = rng.choice([f"    x = {ternary(rng)};", f"    y = _SHIFTL({ternary(rng)}, 12, 12);", f"    g({ternary(rng)}, 1);",
                           f"    h = {ternary(rng)} + {ternary(rng)};"])
        out.append(stmt)
        if rng.random() < .3:
            out.append("    " + common.c_text(rng, 3).replace("\n", " "))
    out.append("}")
    return "\n".join(out)


def variants(rng):
    return [source(rng), rng.choice(["f"] * 9 + ["z"])]


FUNCTIONS = {"ternary_min_max_orientation.variants": variants}
