"""Generators for argument_passthrough_to_callees (tests/module_diff.py): argument-less calls and MIPS with branches."""

CALLEES = ["func_80024130", "func_80023E58", "func_80025000", "helper"]


def asm(rng, callees):
    lines = ["glabel func_800242A8", "/* 24EA8 800242A8 27BDFFE8 */  addiu      $sp, $sp, -0x18"]
    test_reg = rng.choice(["$a2", "$a1", "$a0", "$a3"])
    lines.append(f"/* 0 */  andi       {rng.choice(['$v0', test_reg])}, {test_reg}, 0x10")
    branch = rng.choice(["bnez $v0, .L1", "beqz $v0, .L1", "bnel $v0, $zero, .L1", "beql $v0, $zero, .L1", "bne $v0, $zero, .L1"])
    lines.append("/* 0 */  " + branch)
    lines.append("/* 0 */  " + rng.choice(["sw $ra, 0x10($sp)", "nop", "move $a2, $zero", "addiu $a0, $zero, -0x14", "lw $a1, 0($sp)"]))
    if rng.random() < .15:
        lines.append("/* 0 */  jal func_80001000\n/* 0 */  nop")
    lines.append(f"/* 0 */  jal {callees[0]}")
    lines.append("/* 0 */  " + rng.choice(["nop", "nop", "move $a1, $v0"]))
    if rng.random() < .7:
        lines.append("/* 0 */  j .L2\n/* 0 */  nop")
    lines.append(".L1:")
    if rng.random() < .3:
        lines.append(f"/* 0 */  {rng.choice(['addiu $a1, $zero, 0x5', 'lw $a3, 4($sp)', 'sw $a2, 8($sp)', 'move $t0, $a2'])}")
    lines.append(f"/* 0 */  jal {callees[1]}")
    lines.append("/* 0 */  nop")
    if rng.random() < .1:
        lines.append(f"/* 0 */  jal {callees[0]}\n/* 0 */  nop")
    lines.append(".L2:")
    r = rng.random()
    if r < .85:
        lines.append("/* 0 */  lw $ra, 0x10($sp)\n/* 0 */  jr $ra\n/* 0 */  addiu $sp, $sp, 0x18")
    elif r < .93:
        lines.append("/* 0 */  jr $v0\n/* 0 */  nop")
    lines.append("endlabel func_800242A8")
    text = "\n".join(lines)
    if rng.random() < .03:
        return rng.choice(["", "glabel x\nendlabel x", "nothing here"])
    return text


def args(rng):
    callees = rng.sample(CALLEES, 2)
    sig = rng.choice(["s32 arg2", "s32 arg2", "s32 arg0, s32 arg1, s32 arg2", "void", "", "u8 *arg1", "unsigned int arg0", "s32 arg1, s32 arg0", "s32 a", "f32 arg0", "s32 arg0, s32 arg2", "M2C_UNK arg3",
                      "s32\n arg2", "const char *arg1"])
    c1 = rng.choice(["{0}()", "{0}()", "{0}( )", "{0}(arg2)", "{0}()"]).format(callees[0])
    c2 = rng.choice(["{0}()", "{0}()", "{0}()"]).format(callees[1])
    body = f"    if (!(arg2 & 0x10)) {{\n        {c1};\n        return;\n    }}\n    {c2};\n"
    if rng.random() < .1:
        body = body.replace("return;", "arg2 = 1;\n        return;")
    if rng.random() < .05:
        body = "    arg2++;\n" + body
    decl = ""
    for c in callees:
        decl += rng.choice([f"M2C_UNK {c}();                            /* extern */\n", f"void {c}();\n", f"void {c}(s32);\n", f"void {c}(void);\n", ""])
    src = "typedef int s32;\ntypedef s32 M2C_UNK;\n\n" + decl + f"\nvoid func_800242A8({sig}) {{\n{body}}}\n"
    header = rng.choice([None, "", f"void {callees[0]}(s32 a);\n", f"extern void {callees[1]}();\n"]) if rng.random() < .3 else ""
    if header is None:
        header = ""
    return [src, rng.choice(["func_800242A8"] * 25 + ["nope"]), asm(rng, callees) if rng.random() < .95 else None,
            rng.choice(["mips", "mips", "mips", None, "arm"]), header]


FUNCTIONS = {"argument_passthrough_to_callees.variants": args}
