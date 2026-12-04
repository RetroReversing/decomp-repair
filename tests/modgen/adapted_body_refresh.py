"""Generators for adapted_body_refresh: a donor body with stale `D_` globals, a collapsed callee and a missing exit call, against target assembly."""


def asm_text(rng):
    lines = ["glabel func_80001000"]
    held = rng.random() < .7
    if held:
        lines.append("/* 1 */ lui $s5, " + rng.choice(["(0x8016A3B8 >> 16)", "%hi(D_8016A3B8)", "0x8016", "0x8017"]))
    for _ in range(rng.randint(1, 4)):
        op = rng.choice(["lw", "sw", "lh", "lbu", "sb", "lwc1"])
        if held and rng.random() < .6:
            lines.append(f"/* 2 */ {op} $v0, {rng.choice(['-0x5C98', '0x10', '4', '-8'])}($s5)")
        else:
            lines.append(f"/* 2 */ {op} $v0, %lo(D_{rng.choice(['8016A3B8', '80123456', '8010D784'])}{rng.choice(['', ' + 4', ' + 0x10'])})($at)")
    lines.append("/* 3 */ lw $ra, 0x1C($sp)") if rng.random() < .3 else None
    for _ in range(rng.randint(0, 3)):
        lines.append(rng.choice(["/* 4 */ addiu $a0, $zero, 2", "li $a0, 1", "move $a0, $zero", "addiu $a0, $zero, 2", "li $a0, 2", "addiu $a0, $zero, 08" if rng.random() < .05 else "li $a0, 1"]))
        lines.append("/* 5 */ jal " + rng.choice(["func_8000A000", "func_8000B000", "g"]))
        lines.append(rng.choice(["nop", "addiu $a0, $zero, 1", "li $a0, 2", "li $a1, 3"]))
    if rng.random() < .5:
        lines += ["lbl_1:", "/* 6 */ addiu $v0, $v0, -3", "/* 7 */ sltiu $at, $v0, 5", "bne $at, $zero, lbl_1", "jr $v0"]
        lines += [rng.choice(["nop", "jr $t0"])]
    if rng.random() < .5:
        lines += ["/* 8 */ bnez $v0, lbl_1", "/* 9 */ lui $a0, 0x8012", "ori $a0, $a0, (0x8012ABCD & 0xFFFF)" if rng.random() < .6 else "addiu $a0, $a0, 5",
                  "jal func_8000C000", rng.choice(["nop", "li $a1, 7"]), "lw $ra, 0x14($sp)", "jr $ra"]
    return "\n".join(lines) + "\n"


def src(rng):
    ext = "".join(f"extern s32 D_{a};\n" for a in ["8016A3B8", "80123456", "8010D784", "801AAAAA"] if rng.random() < .8)
    ext += rng.choice(["", "extern u8 D_80200000;\n", "extern char D_80200004;\n"])
    calls = []
    for _ in range(rng.randint(1, 4)):
        calls.append(rng.choice(["    func_8000A000(2);", "    func_8000A000(1);", "    func_8000B000(1);", "    func_8000B000(2);", "    func_8000A000(0x2);",
                                 "    func_8000A000();", "    func_8000B000(2);", "    x = D_8016A3B8 + D_80123456;", "    D_8010D784 = 1;", "    D_801AAAAA = 2;"]))
    sw = rng.choice(["", "", "    switch (x) {\n    case 0:\n        a();\n        break;\n    case 1:\n        b();\n        break;\n    }\n"])
    loop = rng.choice(["", "    do {\n        x++;\n    } while (x < 5);\n", "    while (x) {\n        x--;\n    }\n"])
    rt = rng.choice(["void", "void", "s32"])
    pre = rng.choice(["", "", "void func_8000A000(s32 v);\n"])
    return f"{ext}{pre}{rt} f(void) {{\n    s32 x;\n" + "\n".join(calls) + f"\n{sw}{loop}}}\n"


def args(rng):
    header = rng.choice(["", "", "void func_8000A000(s32 v);\n", "void g(s32);\n"])
    return [src(rng), "f" if rng.random() < .95 else "g", asm_text(rng) if rng.random() < .95 else "", header]


FUNCTIONS = {"adapted_body_refresh.variants": args}
