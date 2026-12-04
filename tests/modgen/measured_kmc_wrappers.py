"""Generators for measured_kmc_wrappers (tests/module_diff.py): the four wrappers its own tests build (a copy that returns its destination,
a boolean mask, a uncached word write with a shared status, a void wrapper over ignored callees), rows and source each varied."""


def rows_of(rng, ops, marks):
    rows = [(" ", op, op) for op in ops]
    for at, mark, right in marks:
        if at < len(rows):
            rows[at] = (mark, ops[at], right)
    if rng.random() < .1:
        rows = rows[:rng.randint(0, len(rows))]
    if rng.random() < .05:
        rows = rows + rows
    return rows


def copy(rng):
    offs = rng.choice([(16, 20, 24)] * 6 + [(0, 4, 8), (8, 4, 0)])
    ops = ["lw $v1, ($a1)", "move $v0, $a0", f"sw $v1, {offs[0]}($v0)", "lw $v1, 4($a1)", f"sw $v1, {offs[1]}($v0)", "lw $v1, 8($a1)", "jr $ra", f"sw $v1, {offs[2]}($v0)"]
    if rng.random() < .1:
        ops[2] = ops[2].replace("sw", "sh")
    rows = rows_of(rng, ops, [(1, rng.choice(["<"] * 8 + [" "]), rng.choice([""] * 8 + ["move $v0, $a0"]))])
    so = rng.choice(offs[:2] * 3 + (offs[2] + 4,) if False else list(offs) * 3 + [28])
    cast = rng.choice(["", "(s32) "])
    d, sr = rng.choice([("dst", "src")] * 6 + [("dst", "dst"), ("a", "b")])
    body = (f"    M2C_FIELD({d}, s32 *, {offs[0]}) = M2C_FIELD({sr}, s32 *, 0);\n    M2C_FIELD({d}, s32 *, {offs[1]}) = {cast}M2C_FIELD({sr}, s32 *, 4);\n"
            f"    M2C_FIELD({d}, s32 *, {so}) = M2C_FIELD({sr}, s32 *, {rng.choice([8] * 5 + [12])});\n")
    ret = rng.choice(["void"] * 6 + ["s32"])
    src = f"\n{ret} copy(void *dst, void *src) {{\n{body}}}\n"
    if rng.random() < .1:
        src += "void use(void) { copy(0, 0); }\n"
    return [src, "copy", rng.choice([""] * 4 + ["void copy(void *, void *);"]), rows]


def boolean(rng):
    ops = ["addiu $sp, $sp, -24", "sw $ra, 16($sp)", "jal lookup", "nop", "sltu $v1, $zero, $v0", "negu $v1, $v1", "lw $ra, 16($sp)", "and $v0, $v0, $v1", "jr $ra",
           "addiu $sp, $sp, 24"]
    if rng.random() < .15:
        ops[8] = "jr $ra "
        ops[0] = "addiu $sp, $sp, -0x18"
    rows = rows_of(rng, ops, [(4, rng.choice(["<"] * 6 + [" ", "r"]), rng.choice([""] * 6 + ["slt $v1, $zero, $v0"]))])
    call = rng.choice(["lookup"] * 6 + ["other", "f"])
    src = f"\ns32 {call}(void);\ns32 f(void) {{\n    s32 value;\n    value = {call}();\n    return value & -(value);\n}}\n"
    if rng.random() < .15:
        src = src.replace("-(value)", rng.choice(["-(value )", "-value", "-((u32)value > 0)"]))
    return [src, "f", "", rows]


def callees(rng):
    ops = ["addiu $sp, $sp, -24", "sw $ra, 16($sp)", "jal refresh", "move $a0, $zero", "lui $v0, %hi(ctx)", "lw $v0, %lo(ctx)($v0)", "sb $zero, 4($v0)", "lw $ra, 16($sp)",
           "move $v0, $zero", "jr $ra", "addiu $sp, $sp, 24"]
    if rng.random() < .2:
        ops[0] = "addiu $sp, $sp, -32"
    if rng.random() < .2:
        ops.insert(4, "jal second")
    rows = rows_of(rng, ops, [(ops.index("lui $v0, %hi(ctx)") if "lui $v0, %hi(ctx)" in ops else 4, "r", rng.choice(["lui $v1, %hi(ctx)"] * 5 + ["lui $v0, %hi(ctx)", "lui $a1, 1"]))])
    calls = "    refresh(0);\n" + ("    second(1);\n" if "jal second" in ops and rng.random() < .85 else "")
    ret = rng.choice(["return 0;"] * 6 + ["return refresh(0);"])
    decl = "M2C_UNK refresh(s32);\n" + ("M2C_UNK second(s32);\n" if rng.random() < .8 else "")
    src = f"\n{decl}extern void *ctx;\ns32 f(void) {{\n{calls}    M2C_FIELD(ctx, u8 *, 4) = 0;\n    {ret}\n}}\n"
    if rng.random() < .1:
        src += "\nvoid other(void) { refresh(0); }\n"
    return [src, "f", rng.choice([""] * 5 + ["s32 refresh(s32);"]), rows]


def mmio(rng):
    ops = ["lui $v0, 0xa012", "ori $v0, $v0, 0x1234", "lw $v0, ($v0)", "andi $v0, $v0, 2", "beqz $v0, 0x24", "lui $v0, %hi(D_A0121340)", "sw $a0, %lo(D_A0121340)($v0)",
           "j f+0x28", "move $v0, $zero", "addiu $v0, $zero, -1", "jr $ra", "nop"]
    rows = rows_of(rng, ops, [(5, "r", rng.choice(["lui $at, %hi(D_A0121340)"] * 6 + ["lui $at, %hi(D_A0121344)"]))])
    read = rng.choice(["0xA0121234"] * 6 + ["0xA0121238", "0xA0121234U"])
    out = rng.choice(["D_A0121340"] * 6 + ["D_A0121344", "D_00121340"])
    arg = rng.choice(["value"] * 6 + ["other"])
    ret = rng.choice(["-1"] * 6 + ["-2"])
    mask = rng.choice(["2"] * 6 + ["3", "0x2"])
    src = (f"\nextern s32 {out};\ns32 f(s32 value) {{\n    if (*(volatile s32 *){read} & {mask}) {{ goto write; }}\n    return {ret};\n    write: {{\n"
           f"        {out} = {arg};\n        return 0;\n    }}\n}}\n")
    if rng.random() < .05:
        src = src.replace("value", "__repair_mmio_status", 1)
    return [src, rng.choice(["f"] * 9 + ["g"]), "", rows]


def args(rng):
    return rng.choice([copy, boolean, callees, mmio])(rng)


FUNCTIONS = {"measured_kmc_wrappers.variants": args}
