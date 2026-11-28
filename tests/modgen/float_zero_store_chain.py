"""Generators for float_zero_store_chain: three `M2C_FIELD(p, f32 *, off) = 0.0f;` stores and the target's mtc1 $zero + three swc1."""
MACRO = "#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))"


def args(rng):
    base = rng.choice(["p", "p", "q"])
    offs = rng.sample([0, 4, 8, 12, 16, 0x14, 0x18], 3)
    if rng.random() < .1:
        offs[2] = offs[0]
    fmt = lambda o: rng.choice([str(o), hex(o)]) if rng.random() < .97 else "010"
    stores = []
    for o in offs:
        b = base if rng.random() < .93 else "r"
        stores.append(f"M2C_FIELD({b}, f32 *, {fmt(o)}) = {rng.choice(['0.0f', '0.f', '0F', '0.0F'])};")
    sep = rng.choice(["\n    "] * 8 + [" /* c */ ", " ", "\n    // x\n    "])
    body = sep.join(stores)
    if rng.random() < .3:
        body = "a = 1;\n    " + body + "\n    " + stores[0].replace("0.0f", "0.0f")
    src = f"void func_80001(void) {{\n    {body}\n}}\n"
    if rng.random() < .1:
        src = "#if 1\n" + src
    order = offs if rng.random() < .8 else offs[::-1]
    reg = rng.choice(["f0", "f2"])
    asm = []
    if rng.random() < .9:
        asm.append(rng.choice([f"mtc1 $zero, ${reg}", f"mtc1 $zero,${reg}", "mtc1 $zero, $f4"]))
    for o in order:
        asm.append(f"swc1 ${reg}, {rng.choice([hex(o), str(o)])}($a0)" if rng.random() < .95 else f"swc1 $f6, {o}($a1)")
    asm = "\n".join(asm) + rng.choice(["\n", ""])
    header = rng.choice([MACRO] * 8 + ["", "#define M2C_FIELD(a,b,c) 0"])
    return [src, rng.choice(["func_80001"] * 9 + ["other"]), asm, header]


FUNCTIONS = {"float_zero_store_chain.variants": args}
