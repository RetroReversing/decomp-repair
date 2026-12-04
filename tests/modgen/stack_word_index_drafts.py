"""Generators for stack_word_index_drafts (tests/module_diff.py): the eight-word stack copy assembly (table base, grouped lw/sw, index lookup with divu, exit with
a constant) and the m2c draft that lost the indexed base, both with random mutations."""
REGS = ["$t0", "$t1", "$t2", "$t3", "$t4", "$t5", "$t6", "$t7"]


def asm_args(rng):
    base = rng.choice(["$a1", "$a1", "$t9"])
    sym = rng.choice(["tbl", "D_800B0000"])
    value = rng.choice(["0x12345678", "0xCCCCCCCD", "1000000000"])
    stride = rng.choice(["-32", "-32", "-0x20", "-24"])
    lw = [f"lw {REGS[i]}, {rng.choice([4 * i, hex(4 * i)]) if i else rng.choice(['0', '0x0', ''])}({base})" for i in range(8)]
    sw = [f"sw {REGS[i]}, {4 * i}($sp)" for i in range(8)]
    if rng.random() < .05:
        sw[3] = "sw $t0, 12($sp)"
    if rng.random() < .05:
        lw[5] = lw[5].replace("lw", "lh")
    order = lw[0:3] + sw[0:3] + lw[3:6] + sw[3:6] + lw[6:8] + sw[6:8]
    lines = [f"addiu $sp, $sp, {stride}", f"lui {base}, %hi({sym})", f"addiu {base}, {base}, %lo({sym})"] + order
    lines += ["slti $at, $a0, %s" % rng.choice(["8", "0x8", "8", "9"]), "beqz $at, .L8"]
    lines += ["sll $t8, $a0, 2", "addu $t9, $t8, $sp", "lw $t0, 0($t9)", "divu $zero, $a1, $t0", "j .L9",
              rng.choice(["move $v0, $a3", "addu $v0, $a3, $zero"]), ".L8:", f"lui $a3, ({value} >> 16)", f"ori $a3, $a3, ({value} & 0xFFFF)",
              rng.choice(["move $v0, $a3", "addu $v0, $a3, $zero"]), ".L9:", "jr $ra", "addiu $sp, $sp, %s" % rng.choice(["32", "0x20", "32", "16"])]
    if rng.random() < .1:
        lines.insert(rng.randint(0, len(lines)), rng.choice(["nop", "glabel f", "/* c */ nop"]))
    if rng.random() < .1:
        lines = [f"/* {i * 4:X} 8000{i * 4:04X} 00000000 */  {l}" for i, l in enumerate(lines)]
    return "\n".join(lines) + "\n", sym, value


def src_args(rng, sym, value):
    names = ["sp0", "sp4", "sp8", "spC", "sp10", "sp14", "sp18", "sp1C"]
    decls = "".join(f"    s32 {n};\n" for n in names)
    decls += "    u32 temp_a2;\n    s32 var_v0;\n    s32 i;\n    u32 temp_a3;\n    u32 temp_t0;\n"
    if rng.random() < .05:
        decls += "    s32 i;\n"
    offs = rng.choice([[f"{4 * i}" for i in range(8)], [hex(4 * i) for i in range(8)]])
    copy = "".join(f"    {n} = M2C_FIELD(&{sym}, s32 *, {o});\n" for n, o in zip(names, offs))
    if rng.random() < .05:
        copy = copy.replace(f"&{sym}", "&other", 1)
    count = rng.choice(["8"] * 25 + ["0x8", "7"])
    fall = rng.choice([value] * 8 + ["0x1234", value.lower()])
    body = (f"{decls}    temp_a2 = arg0;\n{copy}    var_v0 = 0;\n    if (temp_a2 <= {rng.choice(['0x3B9ACA00', '1000'])}) {{\n"
            f"        temp_a3 = {rng.choice(['0x10000000', '1'])};\n        i = 0;\n        do {{\n            temp_t0 = *((i * 4) + sp);\n"
            f"            var_v0 |= (temp_a2 / temp_t0) * temp_a3;\n            temp_a2 = temp_a2 % temp_t0;\n            i += 1;\n"
            f"            temp_a3 = temp_a3 >> 4;\n        }} while (i < {count});\n        return var_v0;\n    }}\n    return {fall};\n")
    ext = rng.choice(["extern M2C_UNK %s;\n", "extern s32 %s;\n"] * 6 + ["extern u8 %s;\n"]) % sym
    sig = rng.choice(["s32 func_80001234(u32 arg0)"] * 14 + ["u32 func_80001234(u32 arg0)", "s32 func_80001234(u32 arg1)"])
    src = f"{ext}\n{sig} {{\n{body}}}\n"
    return src


def rewrite(rng):
    asm, sym, value = asm_args(rng)
    if rng.random() < .05:
        sym = "other"
    src = src_args(rng, sym, value)
    header = rng.choice(["", "", "", f"extern s32 {sym};"])
    if rng.random() < .03:
        src += "int __repair_indexed_words;\n"
    return [src, "func_80001234" if rng.random() < .97 else "g", asm, header]


def applies(rng):
    return [asm_args(rng)[0]]


FUNCTIONS = {"stack_word_index_drafts.rewrite": rewrite, "stack_word_index_drafts.applies": applies}
