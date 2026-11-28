"""Generators for shifted_factor_product (tests/module_diff.py): products `A * 2^k * B` with names, members, calls,
subscripts and brackets as the left operand, plus non-power and spoiler factors."""
import random


def operand(rng):
    return rng.choice(["a", "p->x", "s.y.z", "f(a, b)", "arr[i]", "arr[i][j]", "(a + b)", "g(x)[2]", "*q", "(u8) a", "return a", "sizeof(x)",
                       "f(a)->m", "x", "(a)(b)"])


def expr(rng):
    k = rng.choice(["2", "4", "8", "0x10", "3", "1", "0", "16U", "64L", "6", "0x20", "010"])
    return f"{operand(rng)} * {k} * {rng.choice(['b', 'c->d', '(e - f)', 'h(2)', '3'])}"


def args(rng):
    lines = [] if rng.random() > .01 else ["    r = a * 1000000000000000000000000000000000000000 * b;"]
    for _ in range(rng.randint(1, 8)):
        line = rng.choice([f"r = {expr(rng)};", f"r += {expr(rng)} + 1;", f"r = {expr(rng)} * 2 * z;", f"r = a * 2 *= b;", f"r = a ** 4 * b;", f"r = {expr(rng)};"])
        lines.append("    " + line)
    src = "s32 func_80001(s32 a, s32 b) {\n    s32 r;\n" + "\n".join(lines) + "\n    return r;\n}\n"
    if rng.random() < .05:
        src = src.replace("s32 r;", "#if 1\n    s32 r;", 1)
    return [src, rng.choice(["func_80001"] * 9 + ["other"])]


FUNCTIONS = {"shifted_factor_product.variants": args}
