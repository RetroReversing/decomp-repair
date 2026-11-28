"""Generators for sum_before_store_run (tests/module_diff.py)."""
from . import common


def store(rng, bad=False):
    base = rng.choice(["p", "obj", "r", "p", "t"])
    lhs = f"M2C_FIELD({base}, s16 *, {rng.choice(['0x4', '0x8', '0xC'])})"
    val = rng.choice(["0xF", "0", "arg0", "a"])
    if bad and rng.random() < .5:
        val = rng.choice(["call(1)", "g(p)"])
    return f"{lhs} = {val};"


def variants(rng):
    lines = []
    for _ in range(rng.randint(1, 4)):
        lines.append(store(rng, True))
    cast = rng.choice(["", "", "(u16) ", "(s32)  ", "(u8) "])
    sides = [rng.choice(["M2C_FIELD(a, s32 *, 0x10)", "*b", "M2C_FIELD(b->base, s32 *, 0x4)", "M2C_FIELD(a, s32 *, 0x10)", "*q", "x" if rng.random() < .1 else "*c"]) for _ in range(2)]
    op = rng.choice([" + "] * 9 + [" - ", "+"])
    summ = f"({sides[0]}{op}{sides[1]})"
    if rng.random() < .08:
        summ = f"({sides[0]} + f(1))"
    sstore = f"M2C_FIELD(p, s32 *, 0x14) = {cast}{summ};"
    if rng.random() < .2:
        sstore = "do { " + sstore + " } while (0);"
    lines.append(sstore)
    if rng.random() < .5:
        lines.append("call(p);")
    body = "    " + "\n    ".join(lines)
    if rng.random() < .3:
        body = "    if (c) {\n" + body + "\n    }\n    " + rng.choice(["x = 1;", store(rng)])
    if rng.random() < .05:
        body += "\n    {"
    if rng.random() < .1:
        body = body.replace("p, s32", "p, s32{", 1) if rng.random() < .5 else body + "\n    temp_sum = 0;"
    if rng.random() < .1:
        body = common.c_text(rng, 3) + body
    head = rng.choice(["void f(void) {\n", "void f(void)\n{\n", "void f(s32 a) {\n"])
    return [head + body + "\n}\n", "f" if rng.random() < .95 else "g"]


FUNCTIONS = {"sum_before_store_run.variants": variants}
