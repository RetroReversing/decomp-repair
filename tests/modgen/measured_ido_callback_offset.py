"""Generators for measured_ido_callback_offset (tests/module_diff.py): target/candidate listings for the argument-first callback call and the m2c draft
`temp = M2C_FIELD(base, void **, ptr); M2C_FIELD(temp, M2C_UNK (**)(void *), cb)(M2C_FIELD(temp, s16 *, delta) + base);`."""
NAME = "func_80001234"


def variants(rng):
    stack, ptr, delta, cb = rng.choice([(24, 8, 4, 12), (16, 0, 2, 20), (0x28, 0x10, 0x6, 0x1c)])
    if rng.random() < .1:
        ptr += 4
    target = ["nop", f"lw $t9, {stack}($sp)", f"lw $s0, {ptr}($t9)", f"lh $t0, {delta}($s0)", "addu $a0, $t0, $t9", f"lw $t9, {cb}($s0)", "jalr $t9", "nop"]
    c_stack, c_cb, c_delta = stack, cb, delta
    if rng.random() < .1:
        c_stack += 4
    cand = ["nop", f"lh $t0, {c_delta}($s0)", "sll $t1, $t0, 2", f"lw $t2, {c_stack}($sp)", "addu $a0, $t1, $t2", f"lw $t9, {c_cb}($s0)", "jalr $t9"]
    if rng.random() < .1:
        cand[2] = "sll $t1, $t0, 3"
    n = max(len(target), len(cand))
    rows = [["i", target[i] if i < len(target) else "", cand[i] if i < len(cand) else ""] for i in range(n)]
    temp, base = rng.choice([("var_t9", "arg0"), ("tmp", "p")])
    fmtn = lambda v: rng.choice([str(v), hex(v), str(v), "0" + str(v) if rng.random() < .08 else str(v)])
    p_ptr = ptr if rng.random() < .92 else ptr + 4
    sp = lambda: rng.choice(["", " ", "\n    "])
    draft = (f"{temp}{sp()}={sp()}M2C_FIELD({base}, void **, {fmtn(p_ptr)});{sp()}"
             f"M2C_FIELD({temp}, M2C_UNK (**)(void *), {fmtn(cb)})(M2C_FIELD({temp}, s16 *, {fmtn(delta)}) + {base});")
    decl = rng.choice([f"    register void *{temp};\n"] * 6 + [f"    void *{temp};\n", ""])
    pre = rng.choice(["", "", "    /* c */\n", "    volatile int q;\n", "    // x\n", "    x = 1;\n"])
    arg = rng.choice([f"s32 *{base}"] * 6 + [f"u32 *{base}", f"s32 {base}"])
    src = f"void {NAME}({arg}) {{\n{decl}{pre}    {draft}\n    use({base});\n}}\n"
    if rng.random() < .1:
        src = src.replace("use(", "use(%s, " % temp)
    return [src, NAME, "", rows]


FUNCTIONS = {"measured_ido_callback_offset.variants": variants}
