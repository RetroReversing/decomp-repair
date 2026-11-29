"""Generators for zero_difference_locals (tests/module_diff.py): an `if` whose condition tests differences against zero (`(p->a - x0) == 0`,
M2C_FIELD loads, dereferenced loads, locals, literals) joined by `&&`/`||`, with the statements before it that read the pointers, the
narrow locals the `_wide` child declares, and the shapes that make it refuse (calls, assignments, floats, comments, `volatile`)."""
NAME = "func_80001234"
HEADER = "typedef struct {\n    s32 a;\n    s32 b;\n    s16 c;\n    float f;\n    u8 *ptr;\n} Rec;\n"


def operand(rng, locals_):
    return rng.choice([
        "p->a", "p->b", "p->c", "q->a", "q->b", "M2C_FIELD(p, s32 *, 8)", "M2C_FIELD(q, s16 *, 0x10)", "*(s32 *)(p + 4)",
        "*(s16 *)q", "(s32) p->a", "p->f", "p->ptr", "p[3]",
    ] + locals_ * 3 + ["3", "0x10", "7u"])


def difference(rng, locals_):
    left, right = operand(rng, locals_), rng.choice(locals_ + ["3", "q->a", "M2C_FIELD(q, s32 *, 8)", "p->b"])
    form = rng.choice(["(({l} - {r}) {s} 0)", "(({l} - {r}) {s} 0)", "({l} - {r} {s} 0)", "(({l}) - ({r})) {s} 0", "(({l}-{r}) {s} 0)"])
    return form.format(l=left, r=right, s=rng.choice(["==", "!=", "=="]))


def comparison(rng, locals_):
    left, right = operand(rng, locals_), rng.choice(locals_ + ["q->a", "p->b", "0", "NULL", "M2C_FIELD(q, s32 *, 8)"])
    return f"({left} {rng.choice(['==', '!=', '<'])} {right})"


def condition(rng, locals_):
    parts = []
    for _ in range(rng.randint(1, 4)):
        parts.append(comparison(rng, locals_) if rng.random() < .35 else difference(rng, locals_))
    out = parts[0]
    for part in parts[1:]:
        out = rng.choice([f"{out} && {part}", f"{out} || {part}", f"({out}) || ({part})", f"{out} && {part}"])
    return out


def variants(rng):
    locals_ = ["x0", "y0", "w"]
    pre = ""
    for stmt in rng.sample(["    x0 = p->a;\n", "    y0 = q->b;\n", "    w = p->c;\n", "    x0 = M2C_FIELD(p, s32 *, 8);\n",
                            "    w = *(s16 *)q;\n", "    y0 = 5;\n", "    g(x0);\n"], rng.randint(0, 5)):
        pre += stmt
    cond = condition(rng, locals_)
    if rng.random() < .08:
        cond = cond.replace("p->a", "f(p)", 1)
    if rng.random() < .06:
        cond = cond.replace("x0", "(x0 = 2)", 1)
    if rng.random() < .05:
        cond += " && /* note */ x0"
    decl = rng.choice(["    s32 x0;\n    s32 y0;\n    s16 w;\n"] * 4 + ["    s32 x0, y0;\n    s16 w;\n", "    s32 x0;\n    s32 y0;\n    u8 w;\n",
                                                                   "    s32 x0;\n    float y0;\n    s16 w;\n", "    s32 x0;\n    s32 *y0;\n    s16 w;\n"])
    shape = rng.choice(["if ({c}) {{\n        g();\n    }}"] * 5 + ["while (1) {{\n        if ({c}) {{\n            g();\n        }}\n    }}",
                                                                     "if (a) {{\n        x0 = 1;\n    }}\n    if ({c}) g();", "{{\n    if ({c}) g();\n    }}",
                                                                     "if (a == 3) {{ x0 = 2; }} else if ({c}) {{ g(); }}"])
    body = shape.format(c=cond)
    extra = rng.choice([""] * 10 + ["    zdiff1 = 3;\n", "    volatile s32 v;\n", "    asm(\"nop\");\n"])
    src = f"void {NAME}(Rec *p, Rec *q, s32 a) {{\n{decl}{extra}{pre}    {body}\n}}\n"
    return [src, NAME if rng.random() < .96 else "zz", HEADER if rng.random() < .92 else ""]


FUNCTIONS = {"zero_difference_locals.variants": variants}
