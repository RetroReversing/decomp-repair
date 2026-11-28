"""Generators for measured_matrix_products (tests/module_diff.py): target/candidate listings with swapped `lh`/`lw` pairs before `mult`, and a source of
repeated `M2C_FIELD(a, s16 *, N) = (s16) ((u32) (M2C_FIELD(a, s16 *, N) * M2C_FIELD(b, s32 *, M)) >> 15);` products."""
NAME = "func_80001234"
DEFINE = "#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))\n"


def variants(rng):
    rows = []
    for _ in range(rng.randint(1, 3)):
        r1, r2, r3, r4 = rng.sample(["$t0", "$t1", "$t2", "$t3", "$v0", "$v1"], 4)
        off1, off2 = rng.choice(["4($a0)", "0x8($a0)", "16($a1)"]), rng.choice(["8($a1)", "0xc($a1)", "20($a2)"])
        t = [f"lh {r1}, {off1}", f"lw {r2}, {off2}", f"mult {r1}, {r2}"]
        if rng.random() < .85:
            c = [f"lh {r3}, {off1}", f"lw {r1}, {off2}", f"mult {r3}, {r1}"]
            t = [f"lh {r1}, {off1}", f"lw {r3}, {off2}", f"mult {r1}, {r3}"]
            c = [f"lh {r3}, {off1}", f"lw {r1}, {off2}", f"mult {r3}, {r1}"]
            # the candidate's load pair is the target's with the registers exchanged
            c = [f"lh {r3}, {off1}", f"lw {r1}, {off2}", f"mult {r3}, {r1}"]
            c[0], c[1] = f"lh {r3}, {off1}", f"lw {r1}, {off2}"
            t = [f"lh {r1}, {off1}", f"lw {r3}, {off2}", f"mult {r1}, {r3}"]
        else:
            c = list(t)
        if rng.random() < .15:
            c[2] = "mult $a0, $a1"
        for i in range(3):
            rows.append(["i", t[i], c[i]])
        if rng.random() < .3:
            rows.append(["i", "nop", ""])
    if rng.random() < .1:
        rows = rows[:1]
    base, other = rng.sample(["a0", "a1", "p", "q"], 2)
    stmts = []
    for k in range(rng.choice([1, 2, 2, 3, 3, 4])):
        off = rng.choice(["4", "0x8", "12", "0xc"])
        stmts.append(f"    M2C_FIELD({base}, s16 *, {off}) = (s16) ((u32) (M2C_FIELD({base}, s16 *, {off}) * M2C_FIELD({other}, s32 *, {rng.choice(['8', '0x10'])})) >> {rng.choice(['15', '0xF'])});\n")
    if rng.random() < .1:
        stmts[0] = stmts[0].replace(f"M2C_FIELD({base}, s16 *, ", f"M2C_FIELD({other}, s16 *, ", 1)
    if rng.random() < .1:
        stmts.insert(1, "    x = 1\n")
    extra = rng.choice(["", "", "", "    // c\n", "    volatile int v;\n"])
    decls = [f"s16 *{base}", f"s32 *{other}"] if rng.random() < .9 else [f"s16 *{base}", f"s16 *{other}"]
    define = rng.choice([DEFINE] * 9 + ["", DEFINE.replace("(offset)\n", "(offset) + 0\n")])
    src = f"void {NAME}({', '.join(decls)}) {{\n{extra}{''.join(stmts)}}}\n"
    header = ""
    if rng.random() < .5:
        header, src = define, src
    else:
        src = define + src
    if rng.random() < .05:
        header += "typedef volatile s32 vs32;\n"
    return [src, NAME if rng.random() < .96 else "zz", header, rows]


FUNCTIONS = {"measured_matrix_products.variants": variants}
