"""Generators for indirect_call_drafts: the module's own test shapes (staged word index, typed destination, terminal queue, resident table)."""
from decomprepair import indirect_call_drafts as module

from . import common

TABLE = """
lhu $v0, 6($s0)
sll $v0, $v0, 2
lui $at, %hi(handlers)
addu $at, $at, $v0
lw $v0, %lo(handlers)($at)
jalr $v0
move $a0, $s0
"""
SOURCE = """
extern M2C_UNK handlers;

void f(void *entry) {
    do {
        *(&handlers + (M2C_FIELD(entry, u16 *, 6) * 4))(entry);
    } while (ready);
}
"""
SOURCE_B = """
extern M2C_UNK table;
void *f(s32 n) {
    void *result;
    result = *(s32 *)(&table + 32 + (n * 4))(n);
    return result;
}
"""
QUEUE_SETUP = """
addiu $sp, $sp, -0x20
sw $s0, 0x18($sp)
move $s0, $a0
sw $ra, 0x1c($sp)
addiu $a0, $s0, 0x14
addiu $a1, $sp, 0x10
jal receive
addiu $a2, $zero, 1
"""
QUEUE_LOOP = """
.Lend:
j .Lend
nop
lw $ra, 0x1c($sp)
jr $ra
addiu $sp, $sp, 0x20
"""
QUEUE_SOURCE = """
void f(void *obj) {
    M2C_UNK sp10;
    receive(obj + 0x14, &sp10, 1);
    *(&handlers + (M2C_FIELD(obj, u16 *, 6) * 4))();
loop:
    goto loop;
}
"""
RES_SOURCE = """
void f(void *obj) {
    M2C_UNK sp10;
    void *queue;
    queue = obj + 0x14;
loop:
    receive(queue, &sp10, 1);
    *((M2C_FIELD(obj, u16 *, 6) * 4) + (&state + 0x40))();
    send(obj, &sp10);
    queue = obj + 0x14;
    goto loop;
}
"""
RES_ASM = """
addiu $sp, $sp, -40
sw $s0, 24($sp)
move $s0, $a0
sw $s1, 28($sp)
lui $s1, %hi(state + 0x40)
addiu $s1, $s1, %lo(state + 0x40)
sw $ra, 32($sp)
addiu $a0, $s0, 0x14
.Lloop:
addiu $a1, $sp, 16
jal receive
addiu $a2, $zero, 1
lhu $v0, 6($s0)
sll $v0, $v0, 2
addu $v0, $v0, $s1
lw $v0, ($v0)
jalr $v0
nop
jal send
nop
j .Lloop
addiu $a0, $s0, 0x14
"""
SRC_EDITS = [("handlers", "other"), ("* 4)", "* 8)"), ("6)", "8)"), ("+ 32", "+ 36"), ("(entry);", "();"), ("do {", "{"),
             ("0x14", "0x18"), ("receive(", "recv("), ("loop", "again"), ("u16", "u32"), ("&table", "(char *)&table")]
ASM_EDITS = [("jalr $v0", "jalr $v1"), ("6($s0)", "8($s0)"), ("0x14", "0x18"), ("j .Lloop", "j .Lelse"), ("$at", "$t1"),
             ("move $a0, $s0", "nop"), ("move $a0, $s0", "move $a0, $s1"), ("sll $v0, $v0, 2", "sll $v0, $v0, 3"),
             ("jal receive", "jal recv"), ("addu $v0, $v0, $s1", "addu $v0, $v0, $s2"), (".Lloop:\n", ".Lloop:\nmove $s1, $a0\n"),
             ("jalr $v0", "jalr $v0\nnop\njalr $t0"), ("%lo(handlers)", "%lo(table)"), ("%hi(handlers)", "%hi(table)"),
             ("addu $at, $at, $v0", "addu $at, $v0, $zero")]
TABLES = [{}, {"table": 0x100, "handlers": 0x120}, {"table": 0x100, "handlers": 0x100}, {"handlers": 0x100}, {"table": 0x120, "handlers": 0x100}]


def case(rng):
    k = rng.random()
    if k < .3:
        src, asm = SOURCE, TABLE
    elif k < .5:
        src, asm = SOURCE_B, TABLE.replace("handlers", rng.choice(["handlers", "table"]))
    elif k < .7:
        src, asm = QUEUE_SOURCE, QUEUE_SETUP + TABLE.replace("move $a0, $s0", "nop") + QUEUE_LOOP
    else:
        src, asm = RES_SOURCE, RES_ASM
    src = common.mutate(rng, src, SRC_EDITS, rounds=(0, 0, 0, 1, 1, 2))
    asm = common.mutate(rng, asm, ASM_EDITS, rounds=(0, 0, 0, 1, 1, 2))
    return src, "f" if rng.random() < .97 else "nope", asm


def rewrite_args(rng):
    s, n, asm = case(rng)
    return [s, n, asm, rng.choice(["", "", "", "#define __repair_dispatch_table x"]), rng.choice(TABLES), rng.random() < .6]


def applies_args(rng):
    return [case(rng)[2]]


def py_rewrite(source, name, asm, header, table, flag):
    return module.rewrite(source, name, asm, header, table.get if flag else None)


rewrite_args.python = py_rewrite

FUNCTIONS = {"indirect_call_drafts.rewrite": rewrite_args, "indirect_call_drafts.applies": applies_args}
