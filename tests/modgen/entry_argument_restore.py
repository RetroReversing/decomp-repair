"""Generators for entry_argument_restore (tests/module_diff.py): a call argument the target passes through untouched from the caller's own parameter."""


def asm(rng, callees):
    lines = ["glabel update", "addiu      $sp, $sp, -0x18", "sw         $ra, 0x10($sp)", "lui        $v1, %hi(gOther)", "lw         $v1, %lo(gOther)($v1)"]
    for c in callees:
        lines += [rng.choice(["lbu        $a1, 0($v1)", "lbu        $a1, 0($v1)", "move       $a0, $a1", "lw         $a2, 0($sp)", "nop"]),
                  rng.choice(["beq        $a1, $v0, .L1", "nop", "beqz $a0, .L1"]), "nop", f"jal        {c}", "nop"]
        if rng.random() < .15:
            lines += [f"jal        {c}", "nop"]
    lines += [".L1:", "lw         $ra, 0x10($sp)", "jr         $ra", "addiu      $sp, $sp, 0x18", "endlabel update"]
    if rng.random() < .05:
        lines.insert(3, "jr $v0")
    return "\n".join(lines)


def args(rng):
    callees = rng.sample(["releaseEntity", "func_8004904C", "other", "Helper2", "FOO"], rng.randint(1, 3))
    good = rng.random() < .6
    ptype = rng.choice(["void *", "u8 *", "s32", "u8", "float", "unsigned int", "Foo *"])
    prm = f"{ptype}{'' if ptype.endswith('*') else ' '}arg0_in"
    if rng.random() < .15:
        prm += rng.choice([", s32 arg1", ", void *arg1", ", float f"])
    if rng.random() < .05:
        prm = rng.choice(["", "void"])
    protos = ""
    for c in callees:
        protos += rng.choice(["s32 {0}(u8);\n", "s32 {0}(u8);\n", "s32 {0}(void *);\n", "s32 {0}(u8, s32);\n", "s32 {0}();\n", "s32 {0}(...);\n", "extern s32 {0}(s32);\n", ""]).format(c)
    stmts = ["    arg0 = arg0_in;", "    temp_a1_2 = *gOther;"]
    for c in callees:
        a = rng.choice(["temp_a1_2"] * 5 + ["arg0", "arg0_in", "temp_a1_2, 1", "1", "x + 1", "temp_a1_2, temp_a1_2", "gOther", ""])
        stmts.append(f"    {c}({a});")
    if rng.random() < .1:
        stmts.append("    arg0_in = 0;")
    if rng.random() < .1:
        stmts.append("    y = arg0_in;")
    src = f"{protos}extern u8 *gOther;\n\nvoid update({prm}) {{\n    void * arg0;\n    s32 temp_a1_2;\n" + "\n".join(stmts) + "\n}\n"
    a = asm(rng, callees)
    if good and "$a0" in a:
        a = a.replace("move       $a0, $a1", "nop")
    if rng.random() < .1:
        a = rng.choice([None, "", "garbage"])
    return [src, rng.choice(["update"] * 20 + ["g"]), a, rng.choice(["mips", "mips", "mips", "mips", None, "ppc"]), ""]


FUNCTIONS = {"entry_argument_restore.variants": args}
