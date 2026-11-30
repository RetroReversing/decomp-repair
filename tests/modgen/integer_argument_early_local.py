"""Generators for integer_argument_early_local (tests/module_diff.py): literal call arguments after a run of plain statements, with and without the target assembly."""

STMTS = ["temp_s2 = arg0 + 0xD4;", "obj->x = f(temp_s2, &D, 0x64, 0x46);", "g(1, 0x22, 3);", "a = b + 1;", "h(0x46, 0x46);", "obj->y = f(a, b, c, d, 0x46, 0x30);",
         "if (a) { g(0x99); }", "{", "}", "s32 q;", "return f(7);", "k_70 = 5;", "f(0, 1, 0x1F, 2, 0x77);", "u(a, 10, 0X1f);", "ABC(5, 6);", "f(a, b, c, d, 0x46);",
         "while (x) { f(0x55); }", "x = 0;"]
ASM = ["li $a0, 0x46", "addiu $a1, $zero, 70", "ori $a2, $zero, 0x64", "li $t0, 100", "li $v0, -5", "li $a3, 0x1F", "addiu $a1, $zero, 0x22", "lui $at, 0x9", "li $a0, 0x30",
       "li $a1, 99", "li $a1, 22", "li $a0, 85"]


def args(rng):
    lines = []
    for _ in range(rng.randint(1, 7)):
        lines.append("    " + rng.choice(STMTS))
    decl = "    s32 temp_s2;\n    s32 a;\n"
    if rng.random() < .5:
        decl += "    s32 b;\n"
    src = f"void func(s32 arg0, s32 b, s32 c, s32 d) {{\n{decl}" + "\n".join(lines) + "\n}\n"
    if rng.random() < .05:
        src = src.replace("    s32 a;", "    volatile s32 a;")
    asm = "" if rng.random() < .5 else "\n".join(rng.sample(ASM, rng.randint(1, 6)))
    return [src, rng.choice(["func"] * 19 + ["zzz"]), asm]


FUNCTIONS = {"integer_argument_early_local.variants": args}
