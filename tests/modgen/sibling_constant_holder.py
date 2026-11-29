"""Generators for sibling_constant_holder: sibling blocks storing the same non-zero literal to the same field."""


def place(rng, base):
    k = rng.choice(["0x10", "0x14", "8", "a", "b.c"])
    return rng.choice([f"{base}->{k.replace('0x', 'f')}"] * 3 + [f"M2C_FIELD({base}, s32, {k})", f"M2C_FIELD({base}, u8 *, {k})", f"M2C_FIELD({base},  s32 , {k})", f"{base}[1]", f"gx", f"{base} -> m"])


def lit(rng):
    return rng.choice(["1", "2", "0x10", "5", "0", "0x0", "7U", "-1", "0xFFu", "00", "9"] + (["010"] if rng.random() < .03 else []) + ["1", "5", "0x10"] * 4)


def block(rng, base, shared):
    stmts = []
    for _ in range(rng.randint(0, 4)):
        if shared and rng.random() < .6:
            stmts.append(f"{shared[rng.randrange(len(shared))]} = {lit(rng)};")
        else:
            stmts.append(rng.choice([f"{place(rng, base)} = {lit(rng)};", "g();", f"{place(rng, base)} = x;", f"{place(rng, base)} += 3;", f"y = {lit(rng)};"]))
    return "\n        ".join(stmts)


def args(rng):
    name = rng.choice(["f"] * 12 + ["A::f"])
    base = rng.choice(["p", "q"])
    shared = [place(rng, base) for _ in range(rng.randint(1, 3))]
    parts = []
    for _ in range(rng.randint(1, 4)):
        parts.append(f"    if (n > {rng.randint(0, 3)}) {{\n        {block(rng, base, shared)}\n    }}")
    src = f"void {name}(struct S *p, int n) {{\n" + " else ".join(parts) + "\n"
    if rng.random() < .3:
        src += f"    while (n) {{\n        {block(rng, base, shared)}\n    }}\n"
    if rng.random() < .15:
        src += "    held = 1;\n"
    if rng.random() < .1:
        src += "    switch (n) { case 1: x = 1; break; }\n"
    src += "}\n"
    if rng.random() < .05:
        src = src.replace("}\n", "", 1)
    return [src, name if rng.random() < .95 else "g"]


FUNCTIONS = {"sibling_constant_holder.variants": args}
