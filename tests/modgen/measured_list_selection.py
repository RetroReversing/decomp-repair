"""Generators for measured_list_selection (tests/module_diff.py): an m2c-shaped function with a free-list early return and
a fallback do-while walk, the three register rows the repair reads, and random breakages of each condition."""

DEFINE = "#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))"
BAD_DEFINES = ["#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset))) /* x */",
               "#define M2C_FIELD(e, t, o) (*(t)((s8 *)(e) + (o)))", "#define M2C_FIELD(expr, type_ptr, offset) 0"]


def source(rng):
    f, fl, c, r, b = "first", "flag", "cursor", "result", "arg0"
    if rng.random() < .1:
        c = rng.choice([f, fl, r])
    pre = rng.choice(["", "", "    s32 junk;\n"])
    decl = f"    void *{f};\n    s32 {fl};\n    void *{c};\n    s32 {r};\n" if c != f else f"    void *{f};\n    s32 {fl};\n    s32 {r};\n"
    if rng.random() < .1:
        decl = decl.replace(f"s32 {fl}", f"u32 {fl}")
    if rng.random() < .08:
        decl = decl.replace(f"void *{f}", f"const void *{f}")
    early_body = rng.choice(["        func_80001000(arg0);\n"] * 4 + ["        sp10 = 1;\n", "", "        if (arg0) {\n            return 1;\n        }\n"])
    early_ret = rng.choice(["        return 0;\n"] * 8 + ["        return 1;\n"])
    n = rng.choice(["0x10", "16", "0x1CU"])
    body = (f"{pre}{decl}    {f} = M2C_FIELD({b}, void **, {n});\n    {fl} = 0;\n"
            f"    if ({f} != NULL) {{\n{early_body}{early_ret}    }}\n"
            f"    {c} = M2C_FIELD({b}, void **, 0x14);\n    {r} = 0;\n    if ({c} != NULL) {{\n        do {{\n            func_80002000({c});\n"
            f"{rng.choice(['            ' + r + ' = ' + fl + ';' + chr(10)] * 9 + ['            ' + r + ' = 1;' + chr(10)])}"
            f"        }} while ({c} != NULL);\n    }}\n    return {r};\n")
    if rng.random() < .1:
        body = body.replace("do {", "do { break;")
    if rng.random() < .07:
        body = body.replace("flag = 0;", "flag = 0; flag = 0;", 1)
    if rng.random() < .07:
        body = body.replace("    first =", "    /* c */ first =", 1)
    if rng.random() < .05:
        body = body.replace("    first =", "    x = 1\n    first =", 1)
    src = f"s32 f(void *arg0)\n{{\n{body}}}\n"
    if rng.random() < .85:
        src = DEFINE + "\n" + src
    return src


def rows(rng):
    reg = rng.choice(["$s0", "$s1", "$s7", "$s3"])
    out = []
    pool = [(f"sw {reg}, 24($sp)", ""), (f"move {reg}, $zero", "move $a3, $zero"), (f"move $v0, {reg}", "move $v0, $zero"),
            ("lw $v0, 0x10($a0)", "lw $v0, 16($a0)"), ("nop", "nop")]
    for a, b in pool:
        if rng.random() < .96:
            if rng.random() < .1:
                a = a.replace("move", "move  ")
            out.append([rng.randint(0, 9), a, b if rng.random() > .05 else "lw $v0, 0x10($a0)"])
    if rng.random() < .1:
        out.append([5, f"sw {reg}, 0x1c($sp)", f"sw {reg}, 0x1c($sp)"])
    if rng.random() < .1:
        out.append([5, "sw $s2, 0x1c($sp)", ""])
    if rng.random() < .05:
        out.append([6, "ori $v0, $v0, 0x0010", "ori $v0, $v0, 16"])
    rng.shuffle(out)
    return out


def args(rng):
    src = source(rng)
    header = rng.choice(["", "", "typedef volatile s32 vs;\n", "typedef volatile int x; typedef s32 s32;\n"])
    if DEFINE not in src and rng.random() < .8:
        header = rng.choice([DEFINE, DEFINE + "\n#define flag 1"] + BAD_DEFINES) + "\n" + header
    return [src, "f" if rng.random() < .95 else "g", header, rows(rng)]


FUNCTIONS = {"measured_list_selection.variants": args}
