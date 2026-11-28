"""Generators for nonvoid_no_return (tests/module_diff.py): MIPS assembly with a branch, nop slot, `$v0` write and a path
to `jr $ra`, and `void` functions with optional prototypes."""

BR = ["beq $a0, $a1, .L1", "bnez $v0, .L1", "beqz $a0, .L1", "bgez $a0, .L1", "beql $a0, $a1, .L1", "bc1f .L1", "b .L1", "bne $a0,$a1,.L1"]
WRITE = ["addiu $v0, $zero, 1", "lui $v0, 0x8000", "move $v0, $a0", "lw $v0, 4($a0)", "li $v0, 5", "sw $v0, 4($a0)", "addiu $v1, $zero, 1", "nop", "or $v0,$a0,$a1"]
TAIL = ["jr $ra", "nop", "addiu $v0, $zero, 2", "jal foo", "lw $a0, 0($sp)", "sw $v0, 4($a0)", "b .L2", "addiu $sp, $sp, 8", "move $v0, $zero", "bnez $a0, .L2"]


def good(rng):
    return "\n".join(["glabel f", "/* 0 */ addiu $sp, $sp, -0x18", "/* 4 */ " + rng.choice(["bnez $v0, .L1", "beqz $v0, .L1", "beq $a0, $a1, .L1", "bc1f .L1"]), "/* 8 */ nop",
                      "/* c */ " + rng.choice(["addiu $v0, $zero, 1", "lui $v0, 0x8000", "move $v0, $a0", "lw $v0, 0($a0)"]), "/* 10 */ sw $a0, 0($a1)",
                      ".L1:", rng.choice(["/* 14 */ jr $ra", "/* 14 */ addiu $sp, $sp, 8\n jr $ra", "/* 14 */ sw $v0, 4($a0)\n jr $ra", "/* 14 */ move $v0, $a0\n jr $ra", "/* 14 */ jal foo\n jr $ra"]), "nop"])


def asm(rng):
    if rng.random() < .5:
        return good(rng)
    lines = ["glabel f"]
    for _ in range(rng.randint(1, 3)):
        pre = rng.choice(["/* 10 100 */ ", "", "/* 1 */  "])
        lines.append(pre + rng.choice(BR))
        lines.append(rng.choice(["/* 14 */ nop", "nop", "nop", "addiu $a0, $a0, 1"]))
        lines.append("/* 18 */ " + rng.choice(WRITE))
        if rng.random() < .5:
            lines.append(rng.choice(["/* 1c */ jr $ra", "jr $ra"]))
            lines.append("nop")
    lines.append(rng.choice([".L1:", ".L1:", ".L1: ", "L1:", ".L2:"]))
    for _ in range(rng.randint(0, 3)):
        lines.append(rng.choice(TAIL))
    lines.append(rng.choice(["jr $ra", "jr $ra", "jr $ra", "nop"]))
    lines.append(rng.choice(["nop", "endlabel f", ".size f, 0x10", "/* c */"]))
    return "\n".join(lines) + rng.choice(["", "\n", "\r\n"])


def args(rng):
    name = rng.choice(["f"] * 19 + ["g"])
    ret = rng.choice(["void"] * 12 + [ "static void", "extern void", "s32", "static inline void", "unsigned void", "const void"])
    body = rng.choice(["if (g(o) != 0) { o->a = 0; }"] * 5 + ["return;", "return 1;", "return x;", "if (a) { return; }", "o->a = 0;"])
    proto = rng.choice(["", "", "", "", "", "void f(void *o);\n", "extern void f(void *o);\n", "static void f(void);\n", "void g(int);\n"])
    src = f"{proto}{ret} {name}(void *o) {{\n    {body}\n}}\n"
    header = rng.choice(["", "", "", "", "", "", "void f(void *o);", "s32 f(void *o);", "void  g(void);"])
    a = asm(rng) if rng.random() < .7 else rng.choice(["", None, "nop"])
    return [src, rng.choice([name] * 19 + ["h"]), a, header]


def live_args(rng):
    return [asm(rng) if rng.random() < .95 else rng.choice(["", None])]


FUNCTIONS = {"nonvoid_no_return.variants": args, "nonvoid_no_return.live_at_exit": live_args}
