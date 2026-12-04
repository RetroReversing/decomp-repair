"""Generators for measured_halfword_index: a double-scaled `*(((i & M) * 2) + p)` halfword read and the andi/sll/addu/lhu rows."""
NAMES = ["func_80001234", "lookup"]
PERTURB = ["mask", "decl", "idxdecl", "ptr", "macro", "sig", "shift", "noasm", "rowtag", "lhu0", "hexmask", "twice"]


def source(rng, name, p):
    mask = {"mask": "0xF", "hexmask": "0x1F"}.get(p, "0x3F")
    ptr = "q" if p == "ptr" else "p"
    pdecl = "s16" if p == "decl" else "u16"
    sig = f"u16 *{ptr}" if p != "sig" else f"u32 *{ptr}"
    idx = "u32" if p == "idxdecl" else "s32"
    macro = "#define i 1\n" if p == "macro" else ""
    ret = "s32" if p != "sig" else "void"
    use = f"*(((i & {mask}) * 2) + {ptr})"
    if p == "twice":
        use = f"{use} + {use}"
    return f"{macro}{ret} {name}({sig}) {{\n    {idx} i;\n    i = 3;\n    return {use};\n}}\n"


def rows(rng, p):
    mask = 15 if p == "mask" else 63
    tmask = 0x1f if p == "hexmask" else mask
    tl = [f"andi $v0, $a1, {tmask}", "sll $v0, $v0, 1", "addu $v0, $v0, $a0", "lhu $v0, 0($v0)" if p != "lhu0" else "lhu $v0, ($v0)"]
    cl = [f"andi $v0, $a1, {tmask}", f"sll $v0, $v0, {2 if p != 'shift' else 3}", "addu $v0, $v0, $a0", "lhu $v0, ($v0)"]
    return [(rng.choice(["r", " "]), a, b) for a, b in zip(tl, cl)]


def asm(rng, p):
    if p == "noasm":
        return ""
    return rng.choice(["addiu $sp, $sp, -8\nlw $t0, 0($a0)\njr $ra", "lw $t0, 0($a0)\njr $ra", "addiu $sp, $sp, -16\nsw $ra, ($sp)"])


def args(rng):
    name = rng.choice(NAMES)
    p = rng.choice(PERTURB + [None] * 12)
    return [source(rng, name, p), name if rng.random() < .97 else "zz", "", rows(rng, p), asm(rng, p)]


FUNCTIONS = {"measured_halfword_index.variants": args}
