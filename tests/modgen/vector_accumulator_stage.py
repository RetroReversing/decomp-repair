"""Generators for vector_accumulator_stage (tests/module_diff.py): `var = ((temp + height) + buffer[k]) + rest;` after a call that fills a
stack vector, with a zero-carrying union, and spimdisasm-style rows that add the component in the saved register."""

REGS = ["s6", "fp", "s0", "s7"]


def args(rng):
    reg = rng.choice(REGS)
    comp = rng.choice(["2"] * 4 + ["0", "1"])
    temp = f"temp_{reg}" + rng.choice(["", "", "", "_2"])
    typ = rng.choice(["f32"] * 20 + ["float", "s32"])
    union = rng.choice(["    union { u32 word; f32 number; } zero;\n"] * 14 + ["    union { u32 word; s32 number; } zero;\n", "    union { s32 word; f32 number; } zero;\n"])
    zero_init = rng.choice(["    zero.word = 0;\n"] * 10 + ["    zero.word = 1;\n", "    if (state) zero.word = 0;\n", "    zero.word = (u32) k & ~(u32) k;\n"])
    seed = rng.choice(["    var_%s = zero.number;\n"] * 10 + ["    var_%s = 0.0f;\n", "    var_%s = other.number;\n"]) % reg
    pre = rng.choice(["", "", "        prepare();\n"])
    lbl = rng.choice([""] * 12 + ["    L1:\n"])
    fill = rng.choice([f"        fill(buffer, height);\n"] * 12 + ["        fill(&buffer, height);\n", "        other(buffer, height);\n", "        if (c) fill(buffer, height);\n"])
    mid = rng.choice([""] * 8 + [f"        use(var_{reg});\n", "        return;\n", "        goto L1;\n"])
    rest = rng.choice(["finish()"] * 5 + ["1", f"var_{reg}", "a + b"])
    old = f"        {temp} = 0.0f - height;\n"
    if rng.random() < .05:
        old = f"        {temp} = 1.0f - height;\n"
    stmt = f"        var_{reg} = (({temp} + height) + buffer[{comp}]) + {rest};\n"
    if rng.random() < .05:
        stmt = stmt.replace("(({temp}", "((x")
    decls = f"    {typ} buffer[3];\n    {typ} {temp};\n    {typ} var_{reg};\n"
    ext = rng.choice(["extern f32 height;\n"] * 14 + ["extern s32 height;\n", ""])
    body = f"{old}        height = new_height();\n{fill}{pre}{mid}{stmt}"
    wrap = rng.choice([("    if (state) {\n", "    }\n")] * 3 + [("", "")])
    if wrap[0] == "":
        body = body.replace("        ", "    ")
    src = f"{ext}void f(int state) {{\n{union}{decls}{zero_init}{seed}{lbl}{wrap[0]}{body}{wrap[1]}    emit(var_{reg});\n}}\n"
    if rng.random() < .04:
        src = src.replace(f"var_{reg} = zero.number;", f"keep(&var_{reg});\n    var_{reg} = zero.number;")
    base = rng.choice(["0x20"] * 10 + ["0x10"])
    off = hex(int(base, 16) + 4 * int(comp))
    rows = ["jal fill", f"addiu $a0, $sp, {base}", f"lwc1 $f0, {off}($sp)", f"mtc1 ${reg}, $f16", "nop", "add.s $f16, $f16, $f0", f"mfc1 ${reg}, $f16", "jal prepare", "nop"]
    for _ in range(rng.choice([0] * 20 + [1, 2])):
        j = rng.randrange(len(rows))
        rows.insert(j, rng.choice(["mov.s $f0, $f12", "mfc1 $s7, $f16", "lwc1 $f0, 0x24($sp)", "nop", "b out", "mtc1 $zero, $f0", "add.s $f16, $f16, $f2"]))
    if rng.random() < .03:
        rows = rows[:rng.randrange(len(rows))]
    asm = "\n".join(f"/* {i*4:06X} {0x80000000+i*4:08X} 00000000 */ {op}" for i, op in enumerate(rows))
    if rng.random() < .03:
        asm = ""
    if rng.random() < .3:
        src = src.rstrip("\n")
    return [src, rng.choice(["f"] * 50 + ["z"]), asm]


FUNCTIONS = {"vector_accumulator_stage.variants": args}
