"""Generators for zero_store_shared_constant (tests/module_diff.py): `LHS = 0;` stores and the target's store/constant listing."""
from modgen.common import mutate

SOURCE = '''void f(s32 *p) {
    s32 tmp;
    tmp = 0;
    G = 1;
    p->flag = 0;
    M2C_FIELD(p, u8, 0x70) = 0;
    arr[2] = 0;
}
'''
EDITS = [("    tmp = 0;\n", "    tmp = 0;\n    tmp = 3;\n"), ("    G = 1;\n", "    G = 1;\n    H = 1;\n"), ("    G = 1;\n", "    G = 5;\n"), ("    tmp = 0;\n", "    tmp2 = 0;\n"), ("    G = 1;\n", "    G = 0x10;\n"),
         ("    G = 1;\n", "    G = -1;\n"), ("    G = 1;\n", "    G = 1u;\n"), ("    G = 1;\n", "    G = 0x0;\n"), ("    p->flag = 0;\n", ""),
         ("    p->flag = 0;\n", "    p->flag = 0;\n    p->other = 0;\n"), ("    arr[2] = 0;\n", "    return 0;\n"), ("    arr[2] = 0;\n", "    #define X 0\n"),
         ("    arr[2] = 0;\n", "    /* x = 0; */\n    q = 0;\n"), ("    arr[2] = 0;\n", "    goto = 0;\n"), ("void f(s32 *p)", "void f(s32 *p, s32 tmp2)"), ("    tmp = 0;\n", "    tmp2 = 0;\n"),
         ("    tmp = 0;\n", "    p = 0;\n"), ("void f", "void g"), ("    s32 tmp;\n", "    s32 tmp;\n    s32 n;\n    n = 0;\n"), ("    G = 1;\n", "    G = 255;\n    G = 255;\n"),
         ("    G = 1;\n", "    G = -0x1;\n")]


def asm(rng):
    rows = []
    rows.append(rng.choice(["/* 0 */ addiu $a0, $zero, 1", "addiu $a0, $zero, 1", "ori $a0, $zero, 0x1", "addi $a0, $zero, 0x10", "/* 1 */ addiu $a1, $zero, -1", "daddiu $v0, $zero, 5"]))
    for _ in range(rng.randint(0, 6)):
        rows.append(rng.choice(["sb $a0, 4($v0)", "sw $a0, 0x70($v0)", "sw $a0, 8($v0)", "sh $a1, 4($v0)", "sh $zero, 4($v0)", "nop"] * 3 + ["sb $a0, %lo(G)($at)", "sw $a0, 0x70($v0)", "sh $zero, 4($v0)", "sb $zero, 4($v0)", "sw $a1, 0($t0)", "jal foo", "jalr $t9", "nop", "beqz $v0, .L1",
                                "addu $a0, $a1, $a2", "lw $a0, 0($v0)", "sb $s0, 4($v0)", "addiu $s0, $zero, 1", "lui $at, %hi(G)", "j .L2", "bne $a0, $a1, .L3", "swc1 $f0, 4($v0)",
                                "sw $zero, 0($t0) # note", "  sb  $a0 , 4($v0)", "ori $v0, $zero, 0x7", "addiu $a0, $zero, 1", "sw $v0, 8($sp)", "jr $ra"]))
    return "\n".join(rows)


def args(rng):
    rare = rng.random() < .04
    return [mutate(rng, SOURCE, EDITS, (0, 0, 0, 1, 1)), rng.choice(["f"] * 20 + ["g"]), (asm(rng) + "\naddiu $a2, $zero, 010") if rare else rng.choice([asm(rng), asm(rng), asm(rng), "", None])]


FUNCTIONS = {"zero_store_shared_constant.variants": args}
