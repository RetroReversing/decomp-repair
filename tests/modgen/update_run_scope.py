"""Generators for update_run_scope (tests/module_diff.py): loop bodies ending in runs of scalar updates."""


def update(rng, names):
    v = rng.choice(names)
    k = rng.random()
    if k < .25:
        return f"{v}++;"
    if k < .35:
        return f"++{v};"
    if k < .45:
        return f"{v}--;"
    if k < .7:
        return f"{v} += {rng.choice(['4', '8', '0x10', '1', '2U'])};"
    if k < .8:
        return f"{v} -= {rng.choice(['4', '1'])};"
    if k < .9:
        return f"{v} += {rng.choice(names)};"
    return f"{v} = {rng.choice(names)};"


def args(rng):
    names = rng.sample(["off", "c", "q3", "k", "t6", "i", "p"], rng.randint(2, 5))
    decls = [f"    {rng.choice(['s32', 'int', 'u32', 'void *', 'u8 *'])} {n};" if not (n == "p" and rng.random() < .5) else f"    s32 *{n};" for n in names]
    if rng.random() < .15:
        decls.pop()
    pre = "    void *&_ = &%s;\n" % rng.choice(names) if rng.random() < .1 else ""
    ind = "        "
    ups = "\n".join(ind + update(rng, names) for _ in range(rng.randint(1, 4)))
    mid = rng.choice(["", f"{ind}t6 = *lim;\n", f"{ind}if (c) {{\n{ind}    off += 4;\n{ind}}}\n"])
    body = f"    while (i < n) {{\n{mid}{ups}\n    }}\n"
    if rng.random() < .3:
        body = f"    do {{\n{ups}\n{mid}{ups}\n    }} while (t6 >= i);\n"
    extra = rng.choice(["", "", "    off++;\n", "    asm(\"\");\n", "    /* __repair_update_run */\n"])
    src = "void f(s32 n, s32 *lim" + rng.choice(["", ", int z"]) + ") {\n" + "\n".join(decls) + "\n" + pre + body + extra + "}\n"
    return [src, rng.choice(["f"] * 12 + ["zz"])]


FUNCTIONS = {"update_run_scope.variants": args}
