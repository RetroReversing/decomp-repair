"""Generators for default_before_test (tests/module_diff.py): `if (c) { x = K; } else { x = K2; ... }` ladders, some inside enclosing `if` blocks
that end with a literal store."""

CONDS = ["c", "a < b", "a == b", "!c", "!(a <= b)", "a && b", "x->f != 0", "foo(1) >= 2", "a ? b : c", "n = 2"]
LITS = ["0x3E", "0", "-1", "12", "5u", "0X1F"]


def arm(rng, pad, v, inner):
    k1, k2 = rng.choice(LITS), rng.choice(LITS)
    cond = rng.choice(CONDS)
    other = rng.choice([f"{v} = {k2};", f"{v} = {k2};\n{pad}    foo({v});", f"{v}2 = 1;", f"if (d) {{ y = 1; }}"])
    return (f"{pad}if ({cond}) {{ {v} = {k1}; }} else {{\n{pad}    {other}\n{pad}}}"
            if inner < 0 else f"{pad}if ({cond}) {{\n{pad}    {v} = {k1};\n{pad}}} else {{\n{pad}    {other}\n{pad}}}")


def args(rng):
    v = rng.choice(["mode", "m", "x"])
    pad = "    "
    body = [arm(rng, pad, v, rng.choice([-1, 1])) for _ in range(rng.randint(1, 2))]
    text = "\n".join(body)
    if rng.random() < .55:
        tail = rng.choice(["flags = 0;", "flags = 0x10u;", "flags = -2;", "other = 3;", "foo();", "flags = g;"])
        text = f"    if (d) {{\n        n = 1;\n" + "\n".join("    " + l for l in text.split("\n")) + f"\n        {tail}\n    }}"
    decls = "".join(f"    {t} {n};\n" for t, n in [("s32", v), ("s32", "flags"), ("s32", "n"), ("u8", "other")] if rng.random() < .9)
    if rng.random() < .15:
        text = "    #if 1\n" + text + "\n    #endif"
    src = f"void f(int a, int b) {{\n{decls}{text}\n}}\n"
    return [src, rng.choice(["f"] * 19 + ["g"])]


FUNCTIONS = {"default_before_test.variants": args}
