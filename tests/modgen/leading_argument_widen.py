"""Generators for leading_argument_widen (tests/module_diff.py): a prototyped callee in several arms; MIPS with or without a jump table."""


def asm(rng, callees):
    jump = rng.random() < .6
    lines = ["glabel f", "/* 0 */  addiu      $sp, $sp, -0x18", "/* 4 */  sw         $ra, 0x10($sp)"]
    if jump:
        lines += ["/* 8 */  lhu        $v0, 0x24A($a0)", "/* 20 */  jr         $v0", "/* 24 */  nop"]
    else:
        lines += ["/* 8 */  beqz       $a0, .L1", "/* c */  nop"]
    for c in callees:
        lines += [rng.choice(["/* 0 */  addiu      $a1, $zero, 0x12C", "/* 0 */  addiu      $a0, $zero, 0x12C", "/* 0 */  move $a2, $a1", "/* 0 */  lw $a3, 0($sp)", "/* 0 */  nop"]) if rng.random() < .5 else "/* 0 */  nop",
                  f"/* 0 */  jal        {c}", "/* 0 */  nop"]
        if rng.random() < .4:
            lines += [f"/* 0 */  jal        {c}", "/* 0 */  nop"]
    lines += [".L1:", "/* 44 */  lw         $ra, 0x10($sp)", "/* 48 */  jr         $ra", "/* 4C */  addiu      $sp, $sp, 0x18", "endlabel f"]
    return "\n".join(lines)


def args(rng):
    good = rng.random() < .55
    callees = ["g1", "g2", "g3"][:rng.randint(1, 3)]
    nparam = 1 if good else rng.choice([1, 1, 1, 1, 2, 3, 0])
    kinds = ["void *", "s32", "u8 *", "s16"]
    sig = ", ".join(f"{kinds[i]}{'' if kinds[i].endswith('*') else ' '}arg{i}" for i in range(nparam)) or rng.choice(["void", ""])
    if rng.random() < .1 and nparam > 1:
        sig = sig.replace("arg1", "arg2")
    protos = ""
    for c in callees:
        protos += rng.choice(["s32 {0}(s32);\n"] * 6 + ["extern s32 {0}(s32, s32);\n", "s32 {0}();\n", "s32 {0}(void);\n", "s32 {0}(s32, ...);\n", ""]).format(c)
        if rng.random() < .05:
            protos += "s32 %s(s32);\n" % c
    if good:
        protos = "".join(f"s32 {c}(s32);\n" for c in callees)
    stmts = []
    for c in callees:
        for _ in range(rng.randint(1, 3)):
            a = "v" if good else rng.choice(["v"] * 8 + ["v, 1", "arg0", "", " ", "f(v)", "(v, 1)"])
            stmts.append(f"        {c}({a});")
    if rng.random() < .15 and not good:
        stmts.append("        arg0 = 1;")
    if rng.random() < .1:
        stmts.append("        h(&arg0);")
    if rng.random() < .1:
        stmts.append("        f(1);")
    body = "\n".join(stmts)
    src = f"typedef int s32;\n\n{protos}\nvoid f({sig}) {{\n    s32 v;\n\n    if (cond) {{\n{body}\n    }}\n}}\n"
    header = rng.choice(["", "", "", "s32 g2(s32);", "extern s32 g1();", "s32 g3(void);"])
    a = asm(rng, callees) if rng.random() < .93 else rng.choice([None, ""])
    if good:
        a = a if a and "$a0, $zero" not in a else asm(rng, callees).replace("$a0, $zero", "$a1, $zero")
        header = ""
    return [src, rng.choice(["f"] * 20 + ["h"]), a, "mips" if good else rng.choice(["mips", "mips", "mips", None, "arm"]), header]


FUNCTIONS = {"leading_argument_widen.variants": args}
