"""Generators for disjoint_scalar_merge (tests/module_diff.py): integer locals with disjoint lives, loops and declaration lists."""

TYPES = ["s32", "s32", "s32", "u32", "int", "s16", "unsigned int", "unsigned  int", "u8"]


def args(rng):
    ty = rng.choice(TYPES)
    names = rng.sample(["pick", "k", "n", "idx", "a", "b", "i", "tmp"], rng.randint(2, 5))
    decls = []
    pool = list(names)
    while pool:
        take = pool[:rng.randint(1, 3)]
        pool = pool[len(take):]
        t = ty if rng.random() < .85 else rng.choice(TYPES)
        decls.append(f"    {t} {', '.join(take)};" + rng.choice(["", "", " "]))
    stmts = []
    for n in names:
        shape = rng.random()
        if shape < .4:
            stmts.append(f"    {n} = p[{rng.randint(0, 3)}];\n    g = {n} + 1;")
        elif shape < .6:
            stmts.append(f"    {n} = 0;\n    do {{\n        g = g + {n};\n        {n}++;\n    }} while ({n} < 4);")
        elif shape < .75:
            stmts.append(f"    for ({n} = 0; {n} < 8; {n}++) {{\n        p[{n}] = {n};\n    }}")
        elif shape < .85:
            stmts.append(f"    while ({n} != 0) {{\n        {n} = {n} - 1;\n    }}")
        elif shape < .92:
            stmts.append(f"    if ({n} == 3) {{\n        {n} = 0;\n    }}")
        else:
            stmts.append(f"    h({n}); {n} = {rng.choice(['1', 'g'])};")
    rng.shuffle(stmts) if rng.random() < .3 else None
    extra = rng.choice(["", "", "", "    goto out;\n out:\n", "    switch (g) { case 1: break; }\n", "    volatile int z;\n", "    asm(\"nop\");\n", "    while (g) h(g);\n", "    do h(g); while (g);\n", "    for (;;) h(1);\n"])
    pre = "typedef int s32;\nextern s32 g;\n"
    body = "\n".join(decls) + "\n\n" + "\n".join(stmts) + "\n" + extra
    return [f"{pre}void f(s32 *p)\n{{\n{body}}}\n", rng.choice(["f"] * 14 + ["h"])]


FUNCTIONS = {"disjoint_scalar_merge.variants": args}
