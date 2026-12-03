"""Generators for indexed_field_cursor (tests/module_diff.py): the do/while record-cursor assembly (latch with `sltiu`/`bnez`, table read, cursor stores)
and the m2c draft with `M2C_FIELD(cursor, s32 *, off)` stores, both mutated."""


def asm_args(rng):
    cnt, cur, base = rng.sample(["$s0", "$s1", "$s2", "$s3", "$s4"], 3)
    offs = rng.choice([[4, 8], [0, 4, 8], [0x10, 0x14], [8, 12, 16]])
    limit = rng.choice(["4", "0x4", "6", "8"])
    lines = [f"move {base}, $a0", "nop", f"move {cnt}, $zero", f"move {cur}, {base}", ".L5:", f"lw $t0, 0({base})", f"sll $t1, {cnt}, 2",
             "addu $t1, $t1, $t0", "lw $t2, 0($t1)"]
    lines += [f"sw $t2, {o if rng.random() < .8 else hex(o)}({cur})" for o in offs]
    lines += [f"addiu {cnt}, {cnt}, {rng.choice(['1', '0x1'])}", f"sltiu $at, {cnt}, {limit}", "bnez $at, .L5", f"addiu {cur}, {cur}, {rng.choice(['4', '0x4'])}", "jr $ra", "nop"]
    r = rng.random()
    if r < .08:
        lines.insert(lines.index(".L5:") + 1, f"lw $t3, 0({cur})")
    elif r < .13:
        lines.append(f"lw $t3, 0({cur})")
    elif r < .18:
        lines.remove(f"move {cnt}, $zero")
    elif r < .22:
        lines.remove("nop")
        lines[0] = "move $s7, $a1"
    elif r < .26:
        lines = [l.replace("move $t1, ", "addu $t1, ") for l in lines]
    if rng.random() < .15:
        i = next(k for k, l in enumerate(lines) if l.startswith("addu"))
        lines[i] = rng.choice(["addu $t1, $t1, $t0", "addu $t4, $t1, $t0"])
    if rng.random() < .1:
        lines = [f"/* {4 * i:X} */ {l}" if not l.endswith(":") else l for i, l in enumerate(lines)]
    if rng.random() < .1:
        lines.insert(rng.randint(0, len(lines)), "addu $s5, $s6, $zero")
    return "\n".join(lines) + "\n", offs, limit


def src_args(rng, offs, limit):
    cur = rng.choice(["temp_s0", "var_s1"])
    cnt = rng.choice(["i", "temp_s2"])
    fields = "".join(f"        M2C_FIELD({cur}, s32 *, {o if rng.random() < .8 else hex(o)}) = temp_a1;\n" for o in offs)
    if rng.random() < .1:
        fields = fields.replace(" = temp_a1", " = 0", 1)
    typed = rng.choice(["temp_a1 = *((%s * 4) + M2C_FIELD(arg0, void **, 0));", "temp_a1 = *((%s * 4) + M2C_FIELD(arg0, void **, 0));", "temp_a1 = foo(%s);"]) % cnt
    lim = limit if rng.random() < .9 else "9"
    src = (f"void func_80001234(void *arg0, void *arg1) {{\n    void *{cur};\n    u32 {cnt};\n    u32 temp_a1;\n\n    {cnt} = 0;\n    {cur} = arg0;\n    do {{\n"
           f"        {typed}\n{fields}        {cnt} += 1;\n        {cur} += 4;\n    }} while ({cnt} < {lim});\n}}\n")
    if rng.random() < .05:
        src = src.replace("void *arg1", "void *arg1, int z")
    if rng.random() < .05:
        src = src.replace("    do {", "    do {\n        continue;", 1)
    if rng.random() < .05:
        src = src.replace("u32 temp_a1;", "u32 temp_a1;\n    volatile int v;")
    if rng.random() < .05:
        src = src.replace("M2C_FIELD", "FIELD", 1)
    return src


def rewrite(rng):
    asm, offs, limit = asm_args(rng)
    lim = limit if rng.random() < .93 else "7"
    src = src_args(rng, offs, lim)
    header = rng.choice([""] * 6 + ["#define temp_s0 1", "#define i 2"])
    return [src, "func_80001234" if rng.random() < .97 else "g", asm, header]


def applies(rng):
    return [asm_args(rng)[0]]


FUNCTIONS = {"indexed_field_cursor.rewrite": rewrite, "indexed_field_cursor.applies": applies}
