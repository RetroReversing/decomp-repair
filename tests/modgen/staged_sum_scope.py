"""Generators for staged_sum_scope: guarded copy blocks and a quotient followed by m2c's split sum and a range test."""

def quotient(rng):
    q = rng.choice(["q", "quot"])
    load = rng.choice(["(*((u8 *) (p + 4)))", "(*((s16 *) (p)))", "(*((int *) (a + 8)))", "x", "(*((float *) (p)))"])
    div = rng.choice(["3", "10U", "7", "x", "0x10"])
    v = rng.choice(["v", "v", "sum"])
    k = rng.choice(["5", "0x20", "100U", "0"])
    op = rng.choice(["<", "<=", ">", ">="])
    sum_load = rng.choice(["(*((s16 *) (r + 2)))", "(*((u8 *) r))", "z", "g(1)"])
    lines = [f"    {q} = (a * {load}) / {div};"]
    lines.append(f"    {v} = {sum_load};")
    lines.append(f"    {v} = {rng.choice(['m', 'm & 0xFF', 'f(m)'])} + {v};")
    lines.append(f"    if ({v} {op} {k}) {{ go(); }}")
    return "\n".join(lines), v


def guarded(rng):
    n = rng.randint(1, 4)
    stmts = [rng.choice(["a->x = b;", "p[1] = q;", "y = 3;", "foo(a);", "z += 2;", "if (a) b = 1;", "return;"]) for _ in range(n)]
    return "    if (" + rng.choice(["a", "a > 3", "f(a)"]) + ") {\n        " + "\n        ".join(stmts) + "\n    }"


def args(rng):
    parts = []
    if rng.random() < .6:
        parts.append(f"    w = (*((u8 *) (s + {rng.randint(0, 9)}))) + k;")
    if rng.random() < .8:
        parts.append(quotient(rng)[0])
    if rng.random() < .6:
        parts.append(guarded(rng))
    if rng.random() < .2:
        parts.append(rng.choice(["    asm(\"nop\");", "    volatile int t;", ""]))
    rng.shuffle(parts)
    src = "s32 f(s32 a) {\n" + "\n".join(parts) + "\n    return 0;\n}\n"
    return [src, rng.choice(["f"] * 19 + ["g"])]


FUNCTIONS = {"staged_sum_scope.variants": args}
