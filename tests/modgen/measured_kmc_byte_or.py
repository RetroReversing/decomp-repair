"""Generators for measured_kmc_byte_or: a complement-and-OR byte draft and the nor/or/ori + addiu rows that justify it."""
NAMES = ["func_80001234", "mix"]
PERTURB = ["mask", "decl", "field", "other", "macro", "nostmt", "hexmask", "nonor", "noaddiu", "tagspace"]


def source(rng, name, p):
    mask = {"mask": "0x7F", "hexmask": "0xC0U"}.get(p, rng.choice(["0xC0", "192", "0x80"]))
    typ = {"decl": "s32"}.get(p, "u8")
    field = "u16" if p == "field" else "u8"
    out = "other" if p == "other" else "res"
    pre = "if (x) " if p == "nostmt" else ""
    macro = "#define res 1\n" if p == "macro" else ""
    expr = f"M2C_FIELD(a, {field} *, 4) | ~M2C_FIELD(b, u8 *, 5)"
    return f"{macro}void {name}(void *a, void *b) {{\n    {typ} res;\n    {typ} other;\n    {pre}{out} = {expr} | {mask};\n}}\n"


def rows(rng, p):
    value = {"mask": 128}.get(p, 192)
    left = ["lbu $t0, 4($a0)", "lbu $t1, 5($a1)", "nor $t1, $t1, $zero" if p != "nonor" else "xor $t1, $t1, $zero", "or $t0, $t0, $t1",
            f"ori $t0, $t0, {hex(value) if p != 'hexmask' else value}"]
    right = ["lbu $t0, 4($a0)", f"addiu $t2, $zero, {value - 256}" if p != "noaddiu" else "nop", "or $t0, $t0, $t2"]
    n = max(len(left), len(right))
    out = []
    for i in range(n):
        tag = " " if (p == "tagspace" and i == 4) else rng.choice(["r", "r", " "])
        if i == 4 and p != "tagspace":
            tag = "r"
        out.append((tag, left[i] if i < len(left) else "", right[i] if i < len(right) else ""))
    return out


def args(rng):
    name = rng.choice(NAMES)
    p = rng.choice(PERTURB + [None] * 12)
    return [source(rng, name, p), name if rng.random() < .97 else "zz", "", rows(rng, p)]


FUNCTIONS = {"measured_kmc_byte_or.variants": args}
