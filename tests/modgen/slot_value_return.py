"""Generators for slot_value_return (tests/module_diff.py): a loop whose closing branch slot writes `$v0` and falls through to
`jr $ra`, and value-returning functions with a counter and a pointer parameter and no `return`."""
import random

SLOT = ["addu $v0, $s2, $s1", "addiu $v0, $v0, 1", "move $v0, $a0", "or $v0, $a0, $a1", "lw $v0, 4($a0)", "addiu $v1, $zero, 1", "nop", "sll $v0, $a0, 2"]
BR = ["bnez $v0, .L1", "beqz $a0, .L1", "bne $a0, $a1, .L1", "bgez $a0,.L1", "beql $a0, $a1, .L1", "b .L1", "bc1f .L1"]
AFTER = ["jr $ra", "nop", "addiu $sp, $sp, 8", "lw $ra, 0($sp)", "move $v0, $zero", "jal foo", "sw $v0, 4($a0)", "b .L2", "bnez $a0, .L2", ".L2:", "lw $a0, 0($sp)", "j .L3"]


def asm(rng):
    lines = ["glabel f", "/* 0 */ addiu $sp, $sp, -0x18"]
    top = rng.random() < .93
    if top:
        lines.append(rng.choice([".L1:", ".L1:", "L1:", ".L1: "]))
    lines.append("/* 4 */ " + rng.choice(["lw $a0, 0($s0)", "addiu $s1, $s1, 1", "nop"]))
    lines.append("/* 8 */ " + rng.choice(BR))
    lines.append("/* c */ " + rng.choice(SLOT[:5] if rng.random() < .7 else SLOT))
    good = rng.random() < .75
    for _ in range(rng.randint(0, 4)):
        lines.append(rng.choice(["nop", "lw $ra, 0($sp)", "addiu $sp, $sp, 8", ".L2:", "lw $a0, 0($sp)"] if good else AFTER))
    lines.append(rng.choice(["jr $ra", "jr $ra", "jr $ra", "nop"]))
    lines.append(rng.choice(["nop", "endlabel f", ".size f, 0x10", "/* c */"]))
    return "\n".join(lines) + rng.choice(["", "\n", "\r\n"])


def source(rng):
    name = rng.choice(["f"] * 19 + ["g"])
    ret = rng.choice(["s32", "s32", "int", "static s32", "extern u8", "static inline s32", "void *", "const char *", "unsigned int"] * 3 + ["void", "static void"])
    params = rng.choice(["u8 *arg0, s32 arg1", "void *arg0", "s32 *arg0, s32 n", "char *p, int n", "", "void", "u8 *buf"])
    decls = rng.choice(["    s32 i;", "    s32 i, j;", "    register s32 i;", "    s32 i = 0;", "    s32 count;\n    u8 *q;", "", "    s32 i;\n    u8 *p;"])
    inc = rng.choice(["i++", "i += 1", "++i", "i + 1", "count++", "j++", "n += 2", "q++"])
    loop = rng.choice([f"while (i < 4) {{ arg0[i] = 0; {inc}; }}", f"for (i = 0; i < n; i++) {{ {inc}; }}", f"do {{ {inc}; }} while (i < 3);", f"{inc};", "x = 1;"])
    ret_s = rng.choice([""] * 12 + ["return;", "return 1;", "return i;", "return (s32) 0;"])
    proto = rng.choice(["", "", "extern s32 g(void);\n"])
    src = f"{proto}{ret} {name}({params}) {{\n{decls}\n    {loop}\n    {ret_s}\n}}\n"
    return src, rng.choice([name] * 19 + ["h"])


def variants(rng):
    src, name = source(rng)
    a = asm(rng) if rng.random() < .9 else rng.choice(["", None])
    return [src, name, a, rng.choice(["", "s32 f(void);"])]


def slot(rng):
    return [asm(rng) if rng.random() < .95 else rng.choice(["", None])]


FUNCTIONS = {"slot_value_return.variants": variants, "slot_value_return.slot_writes": slot}
