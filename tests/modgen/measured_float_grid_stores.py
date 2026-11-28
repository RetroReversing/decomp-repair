"""Generators for measured_float_grid_stores (tests/module_diff.py): a function with a float m[3][3] parameter, float locals,
nine staged grid stores, and the instruction rows of a diff."""


def canonical(rng):
    """A function the repair fires on: literal-only locals each used once in the staged stores."""
    ind = "    "
    n = rng.randint(4, 7)
    lits = ["1.0f", "0.5f", "2.0f", ".25f", "3.f"]
    decls = [f"{ind}f32 t{i} = {rng.choice(lits)}{rng.choice(['', ' * ' + rng.choice(lits), ' + ' + rng.choice(lits)])};" for i in range(n)]
    decls += [f"{ind}volatile f64 pad[1];"] * (rng.random() < .3)
    if rng.random() < .3:
        decls.append(f"{ind}f32 keep = p->v;")
    cells = [(r, c) for r in range(3) for c in range(3)]
    pool = [f"t{i}" for i in range(n)]
    stores = []
    for r, c in cells:
        pick = pool.pop() if pool and rng.random() < .97 else rng.choice(["1.0f", "keep" if any("keep" in d for d in decls) else "2.0f"])
        stores.append(f"{ind}m[{r}][{c}] = {pick};")
    src = "void f(f32 a, S *p, f32 m[3][3]) {\n" + "\n".join(decls + stores) + "\n}\n"
    rows = [("r", "swc1 $f2, 0x10($sp)", "swc1 $f4, 0x14($sp)")] if rng.random() < .7 else [("r", "mul.s $f0, $f2, $f4", "mul.s $f0, $f4, $f2")]
    return [src, "f", rows]


def args(rng):
    if rng.random() < .4:
        return canonical(rng)
    ind = "    "
    base = rng.choice(["m", "m", "out"])
    n = rng.choice([4, 5, 6, 7, 9])
    names = [f"t{i}" for i in range(n)]
    good = rng.random() < .7
    decls = []
    for i, nm in enumerate(names):
        r = rng.random() if not good else rng.choice([.1, .2, .5, .5, .5, .5, .5, .72, .9])
        if good and i == len(names) - 1 and rng.random() < .3:
            r = .72
        earlier = names[:i] or ["1.0f"]
        x, y = rng.choice(earlier), rng.choice(earlier)
        if i == 0 or r < .15 or (good and r < .65):
            x, y = rng.choice(["1.0f", "0.5f", ".25f"]), rng.choice(["2.0f", "3.f"])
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
        elif r < .85:
            rhs = f"a * {y}"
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
    pool = list(names)
    rng.shuffle(pool)
    for r, c in cells:
        if pool and rng.random() < (.95 if good else .7):
            choice = pool.pop()
        else:
            choice = rng.choice(names + ["1.0f", "a"] * (rng.random() < .1))
        if rng.random() < (.02 if good else .1):
            choice = f"{choice} + {rng.choice(names)}"
        stores.append(f"{ind}{base}[{r}][{c}] = {choice}{' ' if rng.random() < .03 else ''};")
    if rng.random() < .03:
        stores[4] = stores[4].replace("[1][1]", "[1][0]")
    mid = [""] if rng.random() < .05 else []
    sig = rng.choice([f"f32 {base}[3][3]", f"float {base}[ 3 ][ 3 ]", f"f32 {base}[3][3]", f"f32 {base}[3][4]"])
    body = "\n".join(pad + decls + stores[:4] + (["    x();"] if rng.random() < .03 else []) + stores[4:] + mid)
    src = f"void f(f32 a, f32 b, S *p, {sig}) {{\n{body}\n}}\n"
    rows = []
    for _ in range(rng.randint(0, 4)):
        r = rng.random()
        reg = rng.choice(["$sp", "$a0", "$s1"])
        if r < .4:
            rows.append((rng.choice(["r", "i", "~"]), f"swc1 $f{rng.randint(0, 8)}, {rng.choice(['0x10', '8', ''])}({reg})",
                         f"swc1 $f{rng.randint(0, 8)}, {rng.choice(['0x10', '8', ''])}({rng.choice([reg, reg, '$sp'])})"))
        elif r < .5:
            rows.append((" ", "swc1 $f2, 0x10($sp)", "swc1 $f4, 0x14($sp)"))
        elif r < .8:
            rows.append((rng.choice(["r", "r", "i"]), "mul.s $f0, $f2, $f4", "mul.s $f0, $f4, $f2"))
        else:
            rows.append(("r", "add.s $f0, $f2, $f4", "mul.s $f0, $f4, $f2"))
    return [src, rng.choice(["f"] * 9 + ["g"]), rows]


FUNCTIONS = {"measured_float_grid_stores.variants": args}
