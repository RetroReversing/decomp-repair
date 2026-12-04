"""Generators for unaligned_stack_drafts (tests/module_diff.py): the shapes of tests/test_unaligned_stack_drafts.py, the eight-byte
record loop (stack_copy/rewrite) and the single six-byte channel copy (rewrite_channel), with the asm and the draft varied."""
import random

from modgen.common import mutate

ASM = """
glabel f
addiu $sp, $sp, -0x10
.Lloop:
lwl $v0, 0($t0)
lwr $v0, 3($t0)
lwl $v1, 4($t0)
lwr $v1, 7($t0)
swl $v0, 0($sp)
swr $v0, 3($sp)
swl $v1, 4($sp)
swr $v1, 7($sp)
lbu $v0, 2($sp)
lhu $v0, 4($sp)
lbu $v0, 6($sp)
lbu $v0, 7($sp)
addiu $t0, $t0, 8
addiu $sp, $sp, 0x10
jr $ra
nop
"""
ASM_EDITS = [("swr $v1, 7", "swr $v0, 7"), ("lbu $v0, 6($sp)", "lh $v0, 6($sp)"), ("lwr $v0, 3", "lwr $v0, 2"),
             ("addiu $t0, $t0, 8", "addiu $t0, $t0, 4"), ("-0x10", "-0x20"), ("lwl $v0, 0($t0)", "lwl $v0, 0($sp)"),
             ("$t0", "$8"), ("lbu $v0, 2($sp)", "lbu $v0, 2($sp) # c"), ("0x10\njr", "010\njr"), ("lhu $v0, 4($sp)", "lhu $v0, 4($sp) /* x */"),
             ("addiu $sp, $sp, -0x10", "addiu $sp, $sp, 0x10"), ("lwl $v1, 4", "lwl $v1, 04"), ("($t0)\nlwr $v0", "($t1)\nlwr $v0"),
             ("lbu $v0, 2($sp)\nlhu $v0, 4($sp)\nlbu $v0, 6($sp)\nlbu $v0, 7($sp)\n", "lhu $v0, 4($sp)\nlbu $v0, 6($sp)\nlbu $v0, 7($sp)\n")]

SOURCE = """
extern M2C_UNK items;
extern u8 count;
void f(u16 *arg) {
    M2C_UNK sp0;
    u16 sp4;
    s32 index;
    u16 *result;
    u32 state;
    void *bytes;
    M2C_UNK *row;
    result = arg;
    row = &items;
    index = 0;
    if ((s32) count > 0) {
        bytes = arg + 3;
        do {
            sp0 = M2C_UNALIGNED32(M2C_FIELD(row, M2C_UNK *, 0));
            sp4 = M2C_UNALIGNED32(M2C_FIELD(row, M2C_UNK *, 4));
            state = (u32) (sp2 & 0x30) >> 2;
            M2C_FIELD(bytes, s8 *, 1) = (s8) state;
            if (state == 0) {
                *result = sp4;
                M2C_FIELD(bytes, u8 *, -1) = sp6;
                M2C_FIELD(bytes, u8 *, 0) = sp7;
            }
            index += 1;
            row += 8;
            bytes += 6;
            result += 6;
        } while (index < (s32) count);
    }
}
"""
SOURCE_EDITS = [("= sp7;", "= sp9;"), ("result += 6;", "touch(); result += 6;"), ("arg", "output"), ("count", "input"),
                ("row = &items;", "row = &items + 0x10;"), ("(sp2 & 0x30) >> 2", "(sp2 & 0x130) >> 2"), ("0x30", "0x30U"),
                ("(u32) (sp2 & 0x30) >> 2", "(u32) (sp2 & 0x30) >> 9"), ("row += 8;", "row += 4;"), ("u32 state;", "u32 state;\n    u32 state;"),
                ("u16 *result;", "void *result;"), ("void *bytes;", "M2C_UNK *bytes;"), ("M2C_UNK sp0;", "s32 sp0;"), ("sp4 = M2C", "sp6 = M2C"),
                ("sp7;\n", "sp7;\n    sp7 = 0;\n"), ("(s32) count > 0", "count > 0"), ("0x30", "010")]
CONTEXTS = ["", "", "", "", "extern float D_8000001E;", "#define __m2c_unaligned_index 3", "int __m2c_unaligned_x;", "extern u8 D_8000001E;"]

CHANNEL_ASM = '''addiu $sp, $sp, -16
move $a3, $a1
lui $a2, %hi(table + 32)
addiu $a2, $a2, %lo(table + 32)
blez $a0, .Lread
move $v1, $zero
.Lloop:
addiu $v1, $v1, 1
slt $v0, $v1, $a0
bnez $v0, .Lloop
addiu $a2, $a2, 1
.Lread:
lwl $v0, 0($a2)
lwr $v0, 3($a2)
lb $v1, 4($a2)
lb $a0, 5($a2)
swl $v0, 0($sp)
swr $v0, 3($sp)
sb $v1, 4($sp)
sb $a0, 5($sp)
lbu $v0, 1($sp)
andi $v0, $v0, 192
srl $v0, $v0, 4
bnez $v0, .Lexit
sb $v0, 3($a3)
lbu $v0, 4($sp)
lbu $v1, 3($sp)
sll $v0, $v0, 8
or $v1, $v1, $v0
sh $v1, 0($a3)
lbu $v0, 5($sp)
sb $v0, 2($a3)
.Lexit:
jr $ra
addiu $sp, $sp, 16
'''
CHANNEL_ASM_EDITS = [("lbu $v0, 1($sp)", "lbu $v0, 2($sp)"), ("%lo(table + 32)", "%lo(table + 40)"), ("-16", "-0x10"), ("move $a3, $a1", "addu $a3, $a1, $zero"),
                     (".Lexit", ".Lloop"), ("move $v1, $zero", "addu $v1, $zero, $zero"), ("andi $v0, $v0, 192", "andi $v0, $v0, 0xc0"),
                     ("table + 32", "table"), ("$a2", "$6"), ("jr $ra\n", "jr $ra # x\n"), ("lui $a2, %hi(table + 32)", "glabel f\nlui $a2, %hi(table + 32)"),
                     ("sb $v0, 2($a3)", "sb $v0, 02($a3)"), ("bnez $v0, .Lexit", "beqz $v0, .Lexit")]

CHANNEL_SOURCE = '''extern M2C_UNK table;
void f(s32 count, void *out) {
    M2C_UNK sp0;
    s8 sp4;
    s8 sp5;
    s32 i;
    u32 flags;
    void *src;

    src = (char *)&table + 32;
    i = 0;
    if (count > 0) {
        do {
            i += 1;
            src += 1;
        } while (i < count);
    }
    sp0 = M2C_UNALIGNED32(M2C_FIELD(src, M2C_UNK *, 0));
    sp4 = M2C_FIELD(src, s8 *, 4);
    sp5 = M2C_FIELD(src, s8 *, 5);
    flags = (u32) (sp1 & 0xC0) >> 4;
    M2C_FIELD(out, s8 *, 3) = (s8) flags;
    if (flags == 0) {
        M2C_FIELD(out, s16 *, 0) = (s16) (sp3 | ((u8) sp4 << 8));
        M2C_FIELD(out, u8 *, 2) = (u8) sp5;
    }
}
'''
CHANNEL_EDITS = [("src += 1", "src += 2"), ("sp3 |", "sp2 |"), ("(char *)&table + 32", "&table + 32"), ("(char *)&table + 32", "&table"),
                 ("void *src", "s32 src"), ("void *src", "M2C_UNK *src"), ("u32 flags", "s32 flags"), ("s32 i;", "u32 i;"), ("count", "i"),
                 ("void f(s32 count, void *out)", "void f(s32 count, u8 *out)"), ("+ 32", "+ 0x20"), ("+ 32", "+ 040"), ("M2C_UNK sp0", "s32 sp0"),
                 ("i = 0;", "i = 1;"), ("(u8) sp5", "sp5"), ("0xC0", "0xc0"), ("table", "i")]


def channel_args(rng):
    return [mutate(rng, CHANNEL_SOURCE, CHANNEL_EDITS, (0, 0, 0, 1, 1, 2)), rng.choice(["f"] * 12 + ["g"]),
            mutate(rng, CHANNEL_ASM, CHANNEL_ASM_EDITS, (0, 0, 0, 0, 1, 2)), rng.choice(["", "", "", "int __repair_channel;"])]


def stack_args(rng):
    return [mutate(rng, ASM, ASM_EDITS, (0, 0, 0, 1, 2))]


def rewrite_args(rng):
    if rng.random() < .3:
        c = channel_args(rng)
        return [c[0], c[1], c[2], c[3], [], 0]
    source = mutate(rng, SOURCE, SOURCE_EDITS, (0, 0, 0, 1, 1, 2))
    asm = mutate(rng, ASM, ASM_EDITS, (0, 0, 0, 0, 1))
    load = "lbu $v0, %lo(items + 0x1e)($v0)\n"
    if rng.random() < .4:
        source = source.replace("count >", "M2C_FIELD(&items, u8 *, 30) >").replace("(s32) count);", "(s32) M2C_FIELD(&items, u8 *, 30));")
        asm += load * rng.choice([0, 1, 2, 2, 2])
    table = rng.choice([[["items", 0x80000000], ["D_8000001E", 0x8000001E]], [["items", 0x80000000]], [["items", 0x80000000], ["D_8000001E", 0x80000000]],
                        [["items", 0xFFFFFFF0]], []])
    return [source, rng.choice(["f"] * 12 + ["g"]), asm, rng.choice(CONTEXTS), table, rng.choice([0, 1, 1])]


def rewrite_python(source, name, asm, context, table, flag):
    from decomprepair.unaligned_stack_drafts import rewrite
    return rewrite(source, name, asm, context, resolve=dict(map(tuple, table)).get if flag else None)


FUNCTIONS = {"unaligned_stack_drafts.rewrite_channel": channel_args, "unaligned_stack_drafts.stack_copy": stack_args,
             "unaligned_stack_drafts.rewrite": rewrite_args}
WRAPPERS = {"unaligned_stack_drafts.rewrite": rewrite_python}
