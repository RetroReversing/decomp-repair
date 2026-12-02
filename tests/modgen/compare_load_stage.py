"""Generators for compare_load_stage (tests/module_diff.py): `x = ...; lhs = x; if (x CMP LOAD) {`."""


def args(rng):
    decls = ["    Work work;", "    f32 dist;", "    s32 found;", "    f32 best;", "    f32 a, b;"]
    rng.shuffle(decls)
    decls = decls[:rng.randint(2, 5)]
    if "    f32 dist;" not in decls and rng.random() < .9:
        decls.insert(rng.randint(0, len(decls)), "    f32 dist;")
    if rng.random() < .06:
        decls.append("    volatile s32 vv;")
    lines = ["s32 hit(void *a, void *obj, Lim *limit, f32 *arr)", "{"] + decls
    if rng.random() < .5:
        lines.append("    found = 0;")
    nsites = rng.choice([1, 1, 1, 2, 3])
    for i in range(nsites):
        x = rng.choice(["dist", "dist", "a", "best"])
        lhs = rng.choice(["work.d8", "arr[1]", "*ptr", "p->v", "dist", "found", "work"])
        load = rng.choice(["M2C_FIELD(obj, f32 *, 0x4C)", "limit->radius", "*lim", "arr[i]", "arr[i + 1]", "radius(obj)", "M2C_FIELD(f(obj), f32 *, 4)",
                           "limit", "a->b->c"])
        cmp = rng.choice(["<", ">", "<=", ">=", "==", "<"])
        if rng.random() < .7:
            lines.append(f"    {x} = measure(a, obj);")
        lines.append(f"    {lhs} = {x};")
        if rng.random() < .1:
            lines.append("    found = 2;")
        lines.append(f"    if ({x} {cmp} {load}) {{")
        lines += ["        found = 1;", "    }"]
    lines += ["    return found;", "}"]
    if rng.random() < .05:
        lines.insert(2, "#define Z 1")
    src = "\n".join(lines) + "\n"
    if rng.random() < .03:
        src += "int __compare_load3;\n"
    return [src, rng.choice(["hit"] * 30 + ["x"])]


FUNCTIONS = {"compare_load_stage.variants": args}
