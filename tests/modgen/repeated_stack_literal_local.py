"""Generators for repeated_stack_literal_local: calls repeating a stack literal (bare or masked) after a run of plain stores, with decoys."""

HEAD = ["obj->a = 0x14;", "obj->b = 0;", "D_X = arg0->h - 0x400;", "sp30[0] = arg0->x + 1;", "if (arg0) {", "}", "{", "s32 q;", "k_0x40 = 3;", "g(1, 2);",
        "a = b + 1;", "while (x) { h(1); }", "return f(7);", "x = 0;"]
CALLS = ["obj->c = build(sp30, &D_Y, 0x64, 0x64, 0, 1, 0xFF, 0xFF, 0xFF, 0xFF, 0x40 & 0xFF);",
         "obj->d = build(sp30, &D_Y, 0x78, 0x78, 0, 1, 0xFF, 0xFF, 0xFF, 0xFF, 0x40 & 0xFF);",
         "e = build(sp30, 0x40, 1, 2, 0x40);", "build(a, b, c, d, 0X40);", "build(a, b, c, d, 64);", "obj->e = build(a, 1, 2, 3, 0x41 & 0xFF);",
         "h(a, b, c, d, 0x41, 0x40);", "ABC(a, b, c, d, 0x40);", "f(0, 1, 0x1F, 2, 0x77);", "build(a, b, c, d, 0x40 & 0xFF, 0x40 & 0xFF);",
         "build(a, b, c, d, 007);"]
ASM = ["li $a0, 0x40", "addiu $s2, $zero, 0x40", "ori $a2, $zero, 64", "li $t1, 0xff", "li $a1, 99", "lui $at, 0x9", "li $v0, -5"]


def args(rng):
    lines = []
    for _ in range(rng.randint(0, 8)):
        lines.append("    " + rng.choice(HEAD))
    for _ in range(rng.randint(1, 3)):
        lines.append("    " + rng.choice(CALLS[:2] if rng.random() < .6 else CALLS))
        if rng.random() < .5:
            lines.append("    " + rng.choice(HEAD))
    decl = "    s32 sp30[3];\n    void *obj;\n"
    src = f"void *make(void *arg0) {{\n{decl}\n" + "\n".join(lines) + "\n    return obj;\n}\n"
    if rng.random() < .05:
        src = src.replace("void *obj;", "volatile void *obj;")
    asm = "" if rng.random() < .5 else "\n".join(rng.sample(ASM, rng.randint(1, 5)))
    return [src, rng.choice(["make"] * 19 + ["zzz"]), asm]


FUNCTIONS = {"repeated_stack_literal_local.variants": args}
