"""Generators for or_constant_stage_repairs (tests/module_diff.py): packed-word stores `x = (a | (b << 8)) | 0x19;` and near misses."""


def statement(rng):
    lhs = rng.choice(["x", "*p", "s->w", "tbl[i]", "if", "return", "x.y"])
    a = rng.choice(["a", "(a & 0xFF)", "f(a | 1)", "a[i | 2]", "a || b"])
    b = rng.choice(["b", "(b << 8)", "(b << 8) | c", "c[j]", "(d | e)", "b || c", ""])
    k = rng.choice(["0x19", "25", "0XFF", "1", "k", "0x1g"])
    rhs = rng.choice([f"({a} | {b})", f"({a} | {b}) ", f"({a}) | ({b})", f"({a} | {b} | {c(rng)})", f"{a} | {b}", f"({a} | {b}"])
    pad = rng.choice(["", "    ", "  ", "\t"])
    eq = rng.choice(["=", "=", "=", "=="])
    return f"{pad}{lhs} {eq} {rhs} | {k};"


def c(rng):
    return rng.choice(["c", "(c << 4)"])


def source(rng):
    body = "\n".join(statement(rng) for _ in range(rng.choice([1, 1, 2, 3, 5])))
    if rng.random() < .1:
        body = "    /* x = (a | b) | 1; */\n" + body
    return "void f(void) {\n" + body + "\n}" + rng.choice(["", "\n"])


def variants(rng):
    return [source(rng), rng.choice(["f"] * 9 + ["g"])]


FUNCTIONS = {"or_constant_stage_repairs.variants": variants}
