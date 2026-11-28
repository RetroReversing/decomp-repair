"""Generators for measured_branch_halfword_store (tests/module_diff.py): target/candidate listings with opposite constant order and an m2c
draft `if (t == 0) { v = a; } else { v = b; } M2C_FIELD(base, s16 *, 0) = v;`."""
NAME = "func_80001234"
MACRO = "#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))"


def variants(rng):
    a, b = rng.choice([(1, 2), (5, 9), (0x10, 3), (100, 7)])
    target = ["lw $t0, 0($a0)", "bnez $t1, .L1", "sw $t2, 8($a1)", "j .L2", f"addiu $t3, $zero, {a}", f"addiu $t3, $zero, {b}", "sh $t3, ($a1)"]
    if rng.random() < .1:
        target[5] = f"addiu $t4, $zero, {b}"
    cand = ["lw $t0, 0($a0)", f"addiu $t5, $zero, {b}", f"addiu $t6, $zero, {a}", "sh $t5, ($a1)"]
    if rng.random() < .1:
        cand[1], cand[2] = cand[2], cand[1]
    pad = rng.choice([30, 30, 30, 10, 90])
    n = max(len(target) + pad, len(cand) + pad)
    t_all = ["nop"] * (pad // 2) + target + ["nop"] * (pad - pad // 2)
    c_all = ["nop"] * (pad // 2) + cand + ["nop"] * (pad - pad // 2)
    rows = [["i", t_all[i] if i < len(t_all) else "", c_all[i] if i < len(c_all) else ""] for i in range(n)]
    fmtn = lambda v: rng.choice([str(v), hex(v), f"{v}u"]) if rng.random() < .5 else str(v)
    pa = a if rng.random() < .92 else a + 1
    sp = lambda: rng.choice(["", " ", "\n    "])
    var = rng.choice(["v", "val"])
    test = rng.choice(["flag", "t"])
    base = rng.choice(["p", "arg0"])
    if rng.random() < .05:
        base = var
    typ = rng.choice(["s16"] * 7 + ["s32", "u16"])
    pre = rng.choice(["", "", "", "    /* c */\n", "    volatile int q;\n"])
    stmt = (f"if{sp()}({test} == 0){sp()}{{{sp()}{var} = {fmtn(pa)};{sp()}}}{sp()}else{sp()}{{{sp()}{var} = {fmtn(b)};{sp()}}}"
            f"{sp()}M2C_FIELD({base}, s16 *, 0){sp()}={sp()}{var};")
    extra = rng.choice(["", "", "", f"    use({var});\n"])
    src = f"void {NAME}(s32 {test}, s16 *{base}) {{\n    {typ} {var};\n{pre}    {stmt}\n{extra}}}\n"
    header = rng.choice([MACRO] * 8 + ["", MACRO + "\n#define M2C_FIELD(a, b, c) 0", "#define M2C_FIELD(expr, type_ptr, offset) (x)"])
    return [src, NAME, header, rows]


FUNCTIONS = {"measured_branch_halfword_store.variants": variants}
