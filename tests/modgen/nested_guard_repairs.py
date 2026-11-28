"""Generators for nested_guard_repairs (tests/module_diff.py): `if (A && B) { ... }` with and without else, nested parentheses, calls, `||`, strings and repeated operands."""
NAME = "func_80001234"


def cond(rng):
    a = rng.choice(["slot != -1", "(x > 0)", "f(a)", "a", "(a) ", "p->q", "x == 'a'", "s[1]"])
    b = rng.choice(["slot >= 0", "(y < 3)", "g(b, c)", "w", "(b == 2)", "k & 4", "slot != -1", "k & 4 "])
    form = rng.choice(["{a} && {b}"] * 9 + ["{a} && {b} && z", "{a} || {b}", "({a} && {b})", "{a} && ({b} || c)", "({a} || c) && {b}", "{a} &&", "{a}&&{b}", "{a} && {a}"])
    return form.format(a=a, b=b)


def block(rng, depth=0):
    c = cond(rng)
    inner = rng.choice(["x = 1;", "x = 1;\n        y = 2;", "", "\n\n    foo();\n\n", "if (q) { r(); }"])
    if depth == 0 and rng.random() < .15:
        inner = block(rng, 1)
    tail = rng.choice(["", "", "", " else { z(); }", "\nelse z();"])
    ws = rng.choice([" ", " ", "\n    ", ""])
    return rng.choice(["    ", "", "\t"]) + f"if ({c}){ws}{{\n        {inner}\n    }}{tail}"


def args(rng):
    body = "\n".join(block(rng) for _ in range(rng.randint(1, 5)))
    if rng.random() < .05:
        body = body.replace("{", "{ // x {", 1)
    return [f"void {NAME}(int x) {{\n{body}\n}}\n", NAME if rng.random() < .97 else "zz"]


FUNCTIONS = {"nested_guard_repairs.variants": args}
