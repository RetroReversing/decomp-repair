"""Generators for matrix_index_locals (tests/module_diff.py): table reads indexed by two loads, as C subscripts and as m2c pointer sums."""


def idx(rng):
    return rng.choice(["rec[i].d", "p->c", "*q", "k", "rec[i].c", "*(s32 *)(r + 4)", "n + 1", "x.f", "(*q)", "f(i)", "a ? b : c", "(s8) rec[j].d"])


def args(rng):
    ind = "    "
    lines = []
    for _ in range(rng.randint(1, 4)):
        lhs = rng.choice(["n", "n", "x", "*out", "n +="[:1]])
        r, c = idx(rng), idx(rng)
        form = rng.random()
        if form < .4:
            rhs = f"T[{r}][{c}]"
        elif form < .55:
            rhs = f"T[ {r} ] [ {c} ]"
        elif form < .8:
            k = rng.choice(["0x10", "4", "k", "0x"])
            rhs = f"*((({r}) * {k}) + T) + {c}" if rng.random() < .5 else f"*((({r} * {k}) + T) + ({c}))"
            rhs = rng.choice([f"*(((({r}) * {rng.choice(['0x10', '12'])}) + T) + {c})", f"*({c} + (T + (({r}) * 8)))", rhs])
        elif form < .9:
            rhs = f"T[{r}][{c}] + T[1][2]"
        else:
            rhs = f"g(T[{r}][{c}])"
        stmt = f"{lhs} = {rhs};"
        if rng.random() < .1:
            stmt = f"if (c) {stmt}"
        if rng.random() < .05:
            stmt = f"{lhs} = {rhs} ? 1 : 2;"
        lines.append(ind + stmt)
    if rng.random() < .05:
        lines.insert(0, f"{ind}if (c)")
    pre = "s32 __repair_row;\n" if rng.random() < .03 else ""
    return [f"{pre}void f(void) {{\n" + "\n".join(lines) + "\n}\n", rng.choice(["f"] * 9 + ["g"]), ""]


FUNCTIONS = {"matrix_index_locals.variants": args}
