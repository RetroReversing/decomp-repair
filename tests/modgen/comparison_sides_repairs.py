"""Generators for comparison_sides_repairs: comparisons of loads in the shapes the module reads (fields, cells, typed dereferences, casts, tables)."""


def operand(rng):
    k = rng.random()
    if k < .2:
        return f"M2C_FIELD({rng.choice(['a', 'b', '&limits'])}, {rng.choice(['f32', 'u8', 's32'])} *, {rng.choice(['0x2C', '0', '1', '0x7D'])})"
    if k < .3:
        return f"((Field_{rng.choice(['f32', 's16'])} *) (((char *) {rng.choice(['o', 'p'])}) + {rng.choice(['0x14', '0x7A'])}))->v"
    if k < .4:
        return rng.choice(["*(s32 *)((kind * 4) + D_80010000)", "*(u16 *)(s8 *)(p + 2)", "*(s32 *)&D_80010000", "*(s32 *)(p)", "*(u8 *)D_8001[2]"])
    if k < .6:
        return rng.choice(["x->a", "x->b", "p->q.r", "self->count", "a.b"])
    if k < .75:
        return rng.choice(["a[0]", "b[1]", "v[i]", "c[%d]" % rng.randint(0, 9), "tab[kind]"])
    if k < .85:
        return rng.choice(["(u8) M2C_FIELD(a, u8 *, 0x7C)", "(u32) D_80000000", "(s32) x->a", "(f32)v[1]"])
    if k < .93:
        return rng.choice(["a + 1", "p[0] - 2", "f(x)", "x * y", "-x", "n"])
    return rng.choice(["limit", "D_80000000", "x", "kind", "7"])


def args(rng):
    ind = "    "
    lines = []
    for i in range(rng.randint(1, 5)):
        op = rng.choice(["<", ">", "<=", ">=", "==", "<<", "&&"])
        l, r = operand(rng), operand(rng)
        if rng.random() < .3:
            l = l.replace("0", str(i))
        cond = f"{l} {op} {r}"
        if rng.random() < .3:
            cond = f"!({cond})"
        if rng.random() < .3:
            cond = f"({cond}) && ({operand(rng)} {rng.choice(['<', '>='])} {operand(rng)})"
        lines.append(f"{ind}if ({cond}) {{\n{ind}{ind}g({i});\n{ind}}}")
    if rng.random() < .15:
        lines.append(f"{ind}x = a < b;")
    if rng.random() < .1:
        lines.append(f"{ind}y = c<d>e;")
    src = "void f(void *a, void *b) {\n" + "\n".join(lines) + "\n}\n"
    if rng.random() < .15:
        src = "/* a < b */\n" + src
    return [src, rng.choice(["f"] * 19 + ["z"])]


FUNCTIONS = {"comparison_sides_repairs.variants": args}
