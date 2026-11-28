"""Generators for neighbour_symbol_rebase: extern scalar/pointer/array globals D_xxxxxxxx near each other, referenced in a function."""

TYPES = ["u16", "s32", "u8", "f32", "unsigned short", "volatile u32", "s16", "int"]


def args(rng):
    base = rng.choice([0x800FD900, 0x80100000, 0x800000F0])
    n = rng.randint(2, 6)
    offs = sorted(rng.sample(range(0, 0x80, 4), n))
    syms = []
    decls = []
    for o in offs:
        nm = f"D_{base + o:08X}"
        syms.append(nm)
        kind = rng.random()
        if kind < .45:
            decls.append(f"extern {rng.choice(TYPES)} {nm};")
        elif kind < .65:
            decls.append(f"extern {rng.choice(TYPES)} {nm}[];")
        elif kind < .8:
            decls.append(f"extern {rng.choice(['s32', 'u8'])} {nm}[4];")
        elif kind < .95:
            decls.append(f"extern {rng.choice(['Foo', 'struct Bar', 'const char', 'u8'])} * {nm};")
        else:
            decls.append(f"extern u8 {nm}; /* c */")
    if rng.random() < .15:
        decls.append(decls[0])
    body = []
    for _ in range(rng.randint(1, 6)):
        s = rng.choice(syms)
        form = rng.choice([f"x = {s};", f"y = {s} + 1;", f"{s}[0] = 2;", f"z = {s}[0];", f"p = &{s};", f"if ({s}) {{ w = {s}; }}", f"q = a.{s};", f"f({s}, {s});"])
        body.append("    " + form)
    if rng.random() < .1:
        body.append("    asm(\"nop\");")
    ds = "\n".join(decls)
    src = f"{ds}\nvoid f(s32 a) {{\n    s32 x, y, z, w;\n" + "\n".join(body) + "\n}\n"
    if rng.random() < .1:
        src += f"void g(void) {{ x = {rng.choice(syms)}; }}\n"
    return [src, "f" if rng.random() < .95 else "g"]


FUNCTIONS = {"neighbour_symbol_rebase.variants": args}
