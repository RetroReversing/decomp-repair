"""Generators for measured_float_grid_stores (tests/module_diff.py): a function with a float m[3][3] parameter, float locals,
nine staged grid stores, and the instruction rows of a diff."""


def args(rng):
    ind = "    "
    base = rng.choice(["m", "m", "out"])
    n = rng.choice([4, 5, 6, 7, 9])
    names = [f"t{i}" for i in range(n)]
    decls = []
    for i, nm in enumerate(names):
        r = rng.random()
        earlier = names[:i] + ["a", "b"]
        x, y = rng.choice(earlier), rng.choice(earlier)
        if r < .45:
            rhs = f"{x} * {y}"
        elif r < .6:
            rhs = f"{x} + 1.5f"
        elif r < .7:
            rhs = f"{x}"
        elif r < .75:
            rhs = "p->v"
        elif r < .8:
            rhs = f"{x} * {x}"
        else:
            rhs = f"{x} - {y}"
        kw = rng.choice(["f32", "f32", "float", "register f32"])
        decls.append(f"{ind}{kw} {nm} = {rhs};")
    if rng.random() < .05:
        decls.append(decls[0])
    pad = [f"{ind}volatile f64 pad[1];"] if rng.random() < .3 else []
    cells = [(r, c) for r in range(3) for c in range(3)]
    rng.shuffle(cells)
    if rng.random() < .85:
        cells.sort()
    stores = []
    for r, c in cells:
        choice = rng.choice(names + ["a"] + [f"{rng.choice(names)} * {rng.choice(names)}"] * 2 + [f"{rng.choice(names)} + 0.5f"])
        stores.append(f"{ind}{base}[{r}][{c}] = {choice}{' ' if rng.random() < .03 else ''};")
    if rng.random() < .03:
        stores[4] = stores[4].replace("[1][1]", "[1][0]")
    mid = [""] if rng.random() < .05 else []
    sig = rng.choice([f"f32 {base}[3][3]", f"float {base}[ 3 ][ 3 ]", f"s32 q, f32 {base}[3][3]", f"f32 {base}[3][4]"])
    body = "\n".join(pad + decls + stores[:4] + (["    x();"] if rng.random() < .03 else []) + stores[4:] + mid)
    src = f"void f({sig}, f32 a, f32 b, S *p) {{\n{body}\n}}\n"
    rows = []
    for _ in range(rng.randint(0, 4)):
        r = rng.random()
        reg = rng.choice(["$sp", "$a0", "$s1"])
        if r < .4:
            rows.append((rng.choice(["r", "i", "~"]), f"swc1 $f{rng.randint(0, 8)}, {rng.choice(['0x10', '8', ''])}({reg})",
                         f"swc1 $f{rng.randint(0, 8)}, {rng.choice(['0x10', '8', ''])}({rng.choice([reg, reg, '$sp'])})"))
        elif r < .5:
            rows.append((" ", "swc1 $f2, 0x10($sp)", "swc1 $f4, 0x10($sp)"))
        elif r < .8:
            rows.append((rng.choice(["r", "r", "i"]), "mul.s $f0, $f2, $f4", "mul.s $f0, $f4, $f2"))
        else:
            rows.append(("r", "add.s $f0, $f2, $f4", "mul.s $f0, $f4, $f2"))
    return [src, rng.choice(["f"] * 9 + ["g"]), rows]


FUNCTIONS = {"measured_float_grid_stores.variants": args}
