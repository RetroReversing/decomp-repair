"""Generators for dead_local_stage_repairs (tests/module_diff.py): assignments with compound or loaded operands and dead integer/pointer locals."""


def operand(rng):
    return rng.choice(["a + b", "(a + b)", "a * b", "*(s32 *) (p + 4)", "*(u16 *) (p + 0x10)", "a & 0xFF", "x - 1", "5", "a", "(s32) (a + b)",
                       "*(s32 *) (q)", "a << 2", "c + d + e"])


def stmt(rng, locs):
    dest = rng.choice(locs + ["r", "t", "*p"])
    form = rng.random()
    if form < .5:
        return f"    {dest} = {operand(rng)} + {rng.choice(['c', '1', 'b * 2', '*(s32 *) (p + 8)'])};"
    if form < .7:
        return f"    {dest} = {operand(rng)} * {rng.choice(['c', 'd', '3'])};"
    if form < .85:
        return f"    *p {rng.choice(['+=', '-=', '|=', '&='])} {operand(rng)};"
    return f"    {dest} = {operand(rng)};"


def args(rng):
    ints = rng.sample(["s32", "u32", "int", "register s32", "unsigned int"], rng.randint(1, 3))
    names = ["t0", "t1", "t2"][:len(ints)]
    decls = [f"    {t} {n};" for t, n in zip(ints, names)]
    if rng.random() < .5:
        decls.append("    void *m;")
    if rng.random() < .3:
        decls.append("    s32 r;")
    decls.append("    s32 t;")
    lines = []
    for _ in range(rng.randint(1, 5)):
        lines.append(stmt(rng, names))
        if rng.random() < .4:
            lines.append(f"    {rng.choice(names)} = {rng.choice(['0', 'a', 'a + 1'])};")
        if rng.random() < .3:
            lines.append(f"    use({rng.choice(names + ['r', 't'])});")
    body = "\n".join(lines)
    k = rng.random()
    if k < .3:
        body = "    while (c) {\n" + body + "\n    }"
    elif k < .5:
        body = "    do {\n" + body + "\n    } while (c);"
    elif k < .65:
        body = "    for (a = 0; a < 5; a++) {\n" + body + "\n    }"
    elif k < .8:
        body = "    if (c) {\n" + body + "\n    } else {\n    " + rng.choice(names) + " = 1;\n    }"
    # the initialized-load shape
    extra = ""
    if rng.random() < .35:
        old = rng.choice(["old", "tmp"])
        outer = rng.choice(["keep", "t0"])
        decls += [f"    s32 {old};", f"    s32 {outer};"] if rng.random() < .8 else []
        inner = f"        s32 {old} = *(u16 *) (p + {rng.choice(['4', '0x10'])});\n"
        if rng.random() < .5:
            inner += "        s32 z = 0;\n"
        if rng.random() < .3:
            inner += "        s32 w = c;\n"
        inner += f"        use({old});\n        {outer} = {rng.choice(['0', 'a'])};\n"
        if rng.random() < .5:
            inner += f"        use({outer});\n"
        extra = "    if (c) {\n" + inner + "    }\n"
    src = "void fn(s32 a, s32 b, s32 c, s32 d, s32 e, s32 x, u8 *p, u8 *q) {\n" + "\n".join(decls) + "\n" + extra + body + "\n}\n"
    if rng.random() < .05:
        src = src.replace("    s32 t;", "    volatile s32 t;")
    if rng.random() < .05:
        src = "#define X 1\n" + src
    return [src, rng.choice(["fn"] * 25 + ["x"])]


FUNCTIONS = {"dead_local_stage_repairs.variants": args}
