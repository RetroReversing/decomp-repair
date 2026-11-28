"""Generators for subtable_base_offset (tests/module_diff.py): a table index `T[(e >> 7) + w]` with the window possibly shifted in place."""


def index(rng):
    e = rng.choice(["e", "ent", "v"])
    w = rng.choice(["(x & 0x3F)", "((x >>= 10) & m)", "((x >> 10) & m)", "x", "(x >>= 4)", "((a >>= 2) & 7)", "(x + 1)", "(x) * 2"])
    first = rng.choice([f"({e} >> 7)", f"({e} >> 7)", f"(({e} >> 7))", f"{e}", f"({e} >>= 3)", f"({e} + 1)"])
    op = rng.choice(["+", "+", "+", "-", "*"])
    if rng.random() < .2:
        first, w = w, first
    return f"{first} {op} {w}"


def args(rng):
    base = rng.choice(["T2", "(tab + 4)", "(tab - 0x10)", "( tab+8 )", "tab", "(tab)", "x2"])
    stmts = []
    for _ in range(rng.randint(1, 3)):
        idx = index(rng)
        k = rng.random()
        if k < .6:
            stmts.append(f"    r = {base}[{idx}];")
        elif k < .75:
            stmts.append(f"    r = foo->{base}[{idx}];")
        elif k < .85:
            stmts.append(f"    r = a{base}[{idx}] + {base}[{idx}];")
        else:
            stmts.append(f"    {base}[{idx}] = r;")
    if rng.random() < .3:
        stmts.insert(rng.randrange(len(stmts) + 1), rng.choice(["    x = y;", "    x = 1;", "    q = x;"]))
    if rng.random() < .35:
        stmts = ["    while (n) {", *("    " + s for s in stmts), "    }"]
    if rng.random() < .1:
        stmts.append("    v = *(volatile int *)p;")
    if rng.random() < .1:
        stmts.append("    #if 0")
    src = "void f(void) {\n    s32 r;\n" + "\n".join(stmts) + "\n}\n"
    return [src, "f" if rng.random() < .95 else "zz"]


FUNCTIONS = {"subtable_base_offset.variants": args}
