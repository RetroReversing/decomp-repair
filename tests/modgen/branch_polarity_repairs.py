"""Generators for branch_polarity_repairs (tests/module_diff.py): bit-test branches, else-if chains and m2c's goto tails."""

CONDS = ["p[0] & 0x10", "!(p[0] & 0x10)", "!(p[0] & 0x10)", "!(x & 4)", "!(x & 4)", "x & 4", "!flag", "flag", "a < 4", "a && b", "!(a && b)",
         "g(p)", "i++", "a = b", "M2C_FIELD(p, u16 *, 0x42) & 0x10", "!(M2C_FIELD(p, u16 *, 2) & 0x10)", "!*p", "!(*p & 1)", "!p->f", "p == 0",
         "sizeof(x) & 4", "!(t < 0.0f)", "!   ( p[1] & 0x20 )", "!x[2]"]
NEGATE_ANY = CONDS + ["", " x ", "!(x)", "!(!(x))", "!x == 1", "!(a) + 1", "!p->a[3]", "!(*q).x", "!(a)&&b", "(a)"]
BODIES = ["q[0] = 1;", "q[1] = 255;\n    q[2] = 255;", "v = 191;\n      goto L;", "goto L;", "return 1;", "a[0] = t;\n        goto next;", "x++;"]


def block(rng, depth=0, label="L"):
    kind = rng.random()
    cond = rng.choice(CONDS)
    pad = "  " * (depth + 1)
    b1 = rng.choice(BODIES).replace("L;", label + ";")
    b2 = rng.choice(BODIES).replace("L;", label + ";")
    brace = rng.choice(["{", "\n" + pad + "{"])
    if kind < .35:
        return f"{pad}if ({cond}) {brace}\n{pad}  {b1}\n{pad}}} else {{\n{pad}  {b2}\n{pad}}}\n"
    if kind < .5:
        return f"{pad}if ({cond}) {brace}\n{pad}  {b1}\n{pad}}}\n{pad}else\n{pad}{{\n{pad}  {b2}\n{pad}}}\n"
    if kind < .65:
        d = rng.choice(CONDS)
        tail = rng.choice(["", f" else {{ {b2} }}", f" else if ({rng.choice(CONDS)}) {{ q[3] = 3; }}"])
        return f"{pad}if ({cond}) {{\n{pad}  {b1}\n{pad}}} else if ({d}) {{\n{pad}  {b2}\n{pad}}}{tail}\n"
    if kind < .75:
        return f"{pad}if ({cond}) {{\n{pad}  {b1}\n{pad}}} else if ({rng.choice(CONDS)})\n{pad}  q[4] = 4;\n"
    if kind < .9:
        inner = block(rng, depth + 1, label) if depth < 2 else ""
        return f"{pad}if ({cond}) {{\n{inner}{pad}  {b1}\n{pad}}}\n{pad}else\n{pad}  q[5] = 5;\n"
    return f"{pad}if ({cond}) {{\n{pad}  {b1}\n{pad}}}\n{pad}q[6] = 6;\n"


def function(rng):
    parts = [block(rng) for _ in range(rng.randint(1, 5))]
    if rng.random() < .35:  # the same bit test twice, so groups form
        parts.append(parts[0])
    if rng.random() < .5:
        parts.append(rng.choice(["  L:\n", "  next:\n", ""]) + "  q[7] = 7;\n")
    if rng.random() < .2:
        parts.insert(rng.randint(0, len(parts)), rng.choice(["  M:\n", "  int w;\n  u8 *z;\n", "  switch (a) { case 1: break; }\n"]))
    body = "".join(parts)
    if rng.random() < .25:
        body = f"  do {{\n{body}  }} while (i < n);\n"
    if rng.random() < .2:
        body += "  do {\n" + block(rng) + "  } while (k < n);\n"
    pre = rng.choice(["", "#define Z 1\n"]) if rng.random() < .05 else ""
    return pre + "void f(u16 *p, u8 *q) {\n  s32 v;\n  v = 255;\n" + body + "}\n"


def variants(rng):
    return [function(rng), rng.choice(["f"] * 30 + ["g"])]


def negate_any(rng):
    return [rng.choice(NEGATE_ANY)]


FUNCTIONS = {"branch_polarity_repairs.variants": variants, "branch_polarity_repairs.negate_any": negate_any}
