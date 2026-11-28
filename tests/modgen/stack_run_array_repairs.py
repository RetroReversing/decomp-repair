"""Generators for stack_run_array_repairs: m2c's `f32 sp18; f32 sp1C; ...` runs where the first element's address escapes."""


def args(rng):
    name = rng.choice(["f"] * 9 + ["Foo::bar"])
    ty = rng.choice(["f32", "f32", "s32", "u16", "u8", "M2C_UNK", "f64", "M2C_UNK32"])
    size = {"f32": 4, "s32": 4, "u16": 2, "u8": 1, "M2C_UNK": 4, "f64": 8, "M2C_UNK32": 4}[ty]
    base = rng.choice([0x18, 0x40, 0x68, 0x1C, 0xA])
    n = rng.randint(2, 5)
    offs = [base + i * size for i in range(n)]
    if rng.random() < .1:
        offs[-1] += size
    ind = rng.choice(["    ", "  ", "\t"])
    fmt = rng.choice(["X", "X", "x"])
    nm = lambda o: f"sp{o:{fmt}}"
    decls = "".join(f"{ind}{ty if rng.random() < .93 else rng.choice(['s32', 'f32'])} {nm(o)};\n" for o in offs)
    if rng.random() < .1:
        decls += f"{ind}{ty} {nm(offs[0])};\n"
    mode = rng.choice(["first", "first", "all", "first", "none"])
    uses = []
    if mode in ("first", "none"):
        uses.append(f"get(&{nm(offs[0])});" if mode == "first" else f"get({nm(offs[0])});")
    else:
        uses.append("get(" + ", ".join(f"&{nm(o)}" for o in offs) + ");")
    for o in offs[1:]:
        uses.append(rng.choice([f"{nm(o)} = a * 2;", f"x = {nm(o)} + 1;", f"p->v = {nm(o)};", f"q = &{nm(o)};"]))
    uses.append(f"use({nm(offs[0])});")
    body = decls + ind + ("\n" + ind).join(uses) + "\n"
    if rng.random() < .15:
        body += f"{ind}{nm(offs[1])}[2] = 1;\n"
    src = f"void {name}(int a, struct P *p) {{\n{body}}}\n"
    asm = ""
    if rng.random() < .4:
        ops = rng.choice(["lwc1", "swc1", "lw", "sw"])
        asm = "\n".join(f"/* {i} */ {ops} $f0, {hex(o)}($sp)" for i, o in enumerate(offs[:rng.randint(1, n)]))
    return [src, name if rng.random() < .95 else "g", asm]


FUNCTIONS = {"stack_run_array_repairs.variants": args}
