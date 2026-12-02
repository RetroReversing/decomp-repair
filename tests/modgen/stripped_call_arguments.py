"""Generators for stripped_call_arguments (tests/module_diff.py): an empty call whose target loads arguments (symbol, constant, saved parameter)."""


def asm(rng, callees, nparam):
    lines = ["glabel func_80001000", "/* 0 */  addiu $sp, $sp, -0x18"]
    saved = []
    for i in range(nparam):
        if rng.random() < .8:
            op = rng.choice(["addu $s{0}, $a{0}, $zero", "move $s{0}, $a{0}", "or $s{0}, $a{0}, $zero", "addiu $s{0}, $a{0}, 1"]).format(i)
            lines.append("/* 8 */  " + op)
            saved.append(i)
    if rng.random() < .3:
        lines.append("/* 8 */  lw $s0, 0x10($sp)")
    for c in callees:
        if rng.random() < .15:
            lines += ["/* 0 */  beqz $v0, .L1", "/* 0 */  nop"]
        if rng.random() < .1:
            lines.append(".L9:")
        win = []
        sym = rng.choice(["D_80008000", "D_80009000"])
        for r in range(rng.randint(1, 4)):
            kind = rng.choice(["sym", "sym", "const", "const", "zero", "param", "param", "param", "li", "junk"])
            if kind == "sym":
                win += [f"lui $a{r}, %hi({sym})", f"addiu $a{r}, $a{r}, %lo({sym})"] if rng.random() < .85 else [f"lui $a{r}, %hi({sym})", f"addiu $a{r}, $a{r}, %lo(D_other)"]
            elif kind == "const":
                win.append(rng.choice([f"addiu $a{r}, $zero, 0x7", f"ori $a{r}, $zero, -5", f"addiu $a{r}, $zero, 12"]))
            elif kind == "zero":
                win.append(rng.choice([f"addu $a{r}, $zero, $zero", f"move $a{r}, $zero"]))
            elif kind == "param":
                win.append(f"addu $a{r}, $s{rng.choice(saved or [0])}, $zero")
            elif kind == "li":
                win.append(f"li $a{r}, 0x20")
            else:
                win.append(f"lw $a{r}, 4($sp)")
        if rng.random() < .3:
            win.reverse()
        lines += ["/* 0 */  " + w for w in win]
        lines += [f"/* 20 */ jal {c}", "/* 24 */ " + rng.choice(["nop", "sh $v0, 0x2($s0)", f"addiu $a3, $zero, 3"])]
        if rng.random() < .15:
            lines += [f"/* 20 */ jal {c}", "nop"]
    lines += ["/* 28 */ lw $ra, 0x14($sp)", "/* 30 */ jr $ra", "/* 34 */ addiu $sp, $sp, 0x18"]
    return "\n".join(lines) + "\n"


def args(rng):
    callees = rng.sample(["func_80002000", "func_80003000", "other"], rng.randint(1, 3))
    nparam = rng.choice([1, 1, 2, 3])
    sig = ", ".join(rng.choice(["void *", "s32 ", "u8 *"]) + f"arg{i}" for i in range(nparam))
    if rng.random() < .08:
        sig = rng.choice(["void", "", "s32"])
    protos = "".join(rng.choice(["void {0}(void);\n", "void {0}(void); /* matched */\n", "extern void {0}(void);\n", "void {0}();\n", "void {0}(s32);\n", ""]).format(c) for c in callees)
    decl = rng.choice(["", "", "extern s32 D_80008000;\n", "extern u8 D_80008000[];\n", "extern u8 D_80009000[];\nextern s32 D_80008000;\n"])
    calls = "\n".join("    " + c + rng.choice(["()"] * 6 + ["(arg0)", "( )"]) + ";" for c in callees)
    if rng.random() < .3:
        calls += "\n    " + rng.choice(callees) + "();"
    src = f"{decl}{protos}\nvoid func_80001000({sig}) {{\n    M2C_FIELD(arg0, u16 *, 2) = 0x50;\n{calls}\n}}\n"
    header = rng.choice(["", "", "extern s32 D_80009000;\n", "extern u8 D_80008000[];\n"])
    a = asm(rng, callees, nparam) if rng.random() < .93 else rng.choice([None, ""])
    return [src, rng.choice(["func_80001000"] * 20 + ["x"]), a, rng.choice(["mips", "mips", "mips", None, "ppc"]), header]


FUNCTIONS = {"stripped_call_arguments.variants": args}
