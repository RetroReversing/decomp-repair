"""Generators for relocated_byte_table (tests/module_diff.py): the module's test listing and draft, mutated.

`resolve` travels as a table of [symbol, address] pairs or `none`; WRAPPERS runs the Python with `dict(table).get`."""
from decomprepair import relocated_byte_table as module

ASM = '''
/* 00 80001000 3C068002 */ lui $a2, %hi(storage + 0x20)
/* 04 80001004 24C6F120 */ addiu $a2, $a2, %lo(storage + (0x20 & 0xFFFF))
.Lrepeat:
divu $zero, $a0, $a1
bnez $a1, .Ldivide
nop
break 7
.Ldivide:
mflo $a0
mfhi $v1
/* 20 80001020 3C028002 */ lui $v0, %hi(table_slots + 0x40)
/* 24 80001024 8C423840 */ lw $v0, %lo(table_slots + 0x40)($v0)
addu $v0, $v0, $v1
lbu $v0, ($v0)
addiu $a2, $a2, -1
bnez $a0, .Lrepeat
sb $v0, ($a2)
jr $ra
move $v0, $a2
'''
DRAFT = '''
extern M2C_UNK storage;
extern M2C_UNK table_slots;
u8 *format(u32 arg0, u32 arg1) {
    u32 var_a0;
    u32 temp_hi;
    u8 *var_a2;
    var_a0 = arg0;
    var_a2 = &storage + 0x20;
    do {
        temp_hi = var_a0 % arg1;
        var_a0 = var_a0 / arg1;
        var_a2 -= 1;
        *var_a2 = *(M2C_FIELD(&table_slots, s32 *, 0x40) + temp_hi);
    } while (var_a0 != 0);
    return var_a2;
}
'''
CAST = DRAFT.replace('&storage + 0x20', '(void *)(&storage); var_a2 = (void *)((char *)var_a2 + (s32)(0x20))').replace('= *(M2C_FIELD', '= *(s32 *)(M2C_FIELD')
ADDRESSES = {'storage': 0x8001F100, 'table_slots': 0x80023800, 'D_8001F120': 0x8001F120, 'D_80023840': 0x80023840}
ASM_SWAPS = [("lbu $v0", "lw $v0"), ("mfhi $v1", "mflo $v1"), ("8C423840", "8C423841"), ("%lo(table_slots + 0x40)", "%lo(storage + 0x40)"),
             ("%hi(storage + 0x20)", "%hi(storage)"), ("break 7", "break 0x7"), ("lbu $v0, ($v0)", "lbu $v0, 0($v0)"), ("move $v0, $a2", "addu $v0, $a2, $zero"),
             ("%lo(storage + (0x20 & 0xFFFF))", "%lo(storage + 0x20)"), ("%lo(storage + (0x20 & 0xFFFF))", "%lo(storage)"), ("# x", "# y"),
             ("0x40", "64"), ("addiu $a2, $a2, -1", "addiu $a2, $a2, -0x1"), ("bnez $a1, .Ldivide\nnop", "bnez $a1, .Lother\nnop"), ("%hi(table_slots + 0x40)", "%hi(table_slots)"),
             ("0x20", "010"), ("0x40", "0x4zz")]
SRC_SWAPS = [("+ 0x20", "+ 0x24"), ("M2C_FIELD(&table_slots", "M2C_FIELD(&storage"), ("u8 *var_a2;", "char *var_a2;"), ("u8 *var_a2;", "u32 var_a2;"),
             ("temp_hi = var_a0 % arg1;", "temp_hi = var_a0 % 3;"), ("s32 *, 0x40", "s32 *, 0x44"), ("0x40", "010"), ("0x20", "012"), ("storage", "D_8001F120")]


def variants(rng):
    src = rng.choice([DRAFT, DRAFT, CAST])
    for _ in range(rng.choice([0, 0, 0, 0, 1, 2])):
        a, b = rng.choice(SRC_SWAPS)
        src = src.replace(a, b, 1)
    asm = ASM
    for _ in range(rng.choice([0, 0, 0, 0, 0, 1])):
        a, b = rng.choice(ASM_SWAPS)
        asm = asm.replace(a, b, 1)
    header = rng.choice([""] * 6 + ["extern int D_80023840;", "extern u8 D_8001F120[];", "int x;"])
    table = dict(ADDRESSES)
    if rng.random() < .1:
        table.pop(rng.choice(list(table)))
    if rng.random() < .1:
        table[rng.choice(list(table))] = rng.choice([0x8001F100, 0x80023800, 5, 0x80023840])
    table = None if rng.random() < .05 else sorted(map(list, table.items()))
    return [src, "format" if rng.random() < .96 else "missing", asm, header, table]


def applies(rng):
    asm = ASM
    for _ in range(rng.choice([0, 0, 1, 2])):
        a, b = rng.choice(ASM_SWAPS)
        asm = asm.replace(a, b, 1)
    return [asm]


FUNCTIONS = {"relocated_byte_table.rewrite": variants, "relocated_byte_table.applies": applies}
WRAPPERS = {"relocated_byte_table.rewrite": lambda src, name, asm, header, table: module.rewrite(src, name, asm, header, None if table is None else dict(map(tuple, table)).get)}
