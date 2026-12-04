"""Generators for ido_mapped_poll (tests/module_diff.py): the poll-then-mapped-read target assembly with its names, mask and
labels filled in (and mutated), the matching m2c draft, and a symbol table standing in for `resolve` (WRAPPERS: `table.get`)."""
import random

from . import common
from decomprepair import ido_mapped_poll as module

ASM = """glabel func
lui $t6, %hi({status})
lw $a2, %lo({status})($t6)
addiu $sp, $sp, -8
andi $t7, $a2, {mask}
beqz $t7, {ready}
nop
{poll}:
lui $t8, %hi({status})
lw $a2, %lo({status})($t8)
andi $t9, $a2, {mask}
bnez $t9, {poll}
nop
{ready}:
lui $t0, {zero}
lw $t0, 0($t0)
lui $at, %hi({segment})
or $v0, $zero, $zero
or $t1, $t0, $a0
or $t2, $t1, $at
lw $t3, %lo({segment})($t2)
addiu $sp, $sp, 8
jr $ra
sw $t3, 0($a1)
endlabel func"""

SOURCE = """{pre}s32 {name}(u32 {arg}, u32 *{out}) {{
    if ({status} & {mask}) {{
        do {{
        }} while ({status} & {mask});
    }}
    *{out} = *(*{null} | {arg} | (s32) &{segment});
    return 0;
}}
"""

SYMS = ["D_A4600010", "D_A4300008", "D_B0000000", "D_80000000", "D_A0000000"]


def case(rng):
    status, segment = rng.sample(SYMS, 2)
    mask = rng.choice(["4", "1", "128", "0x80", "16", "4", "65535"] + (["65536", "0"] if rng.random() < .3 else []))
    amask = mask if rng.random() < .95 else rng.choice(["4", "8", "0x4"])
    fields = dict(status=status, segment=segment, mask=amask, ready=".L1", poll=".L2", zero=rng.choice(["(0 >> 16)", "0", "0"] + (["1"] if rng.random() < .1 else [])))
    if rng.random() < .05:
        fields["ready"] = fields["poll"]
    asm = ASM.format(**fields)
    if rng.random() < .08:
        asm = common.mutate(rng, asm, [("lw $a2", "lw $a3"), ("$t7", "$t6"), ("addiu $sp, $sp, 8", "addiu $sp, $sp, 16"), ("jr $ra", "jr $a0"), ("nop\n", ""), ("or $t1", "or $t0")], rounds=(1,))
    if rng.random() < .05:
        asm = asm.replace("lui $t6", "lui $6").replace("$t7", "$15")
    pre = rng.choice([f"extern M2C_UNK {status};\nextern s32 {segment};\n\n", f"extern M2C_UNK {status};\nextern M2C_UNK {segment};\nextern u32 D_00000000;\n\n", "extern u32 D_00000000;\n", f"extern M2C_UNK {status};\nextern s32 {segment};\n", f"extern s32 {status};\nextern M2C_UNK {segment};\n\n", "extern s32 D_00000000;\n" if rng.random() < .1 else ""])
    src = SOURCE.format(pre=pre, name="f", arg=rng.choice(["arg0", "addr"]), out=rng.choice(["arg1", "dst"]), status=status, segment=segment, mask=mask, null=rng.choice(["NULL", "((void *) 0)", "NULL"]))
    if rng.random() < .06:
        src = common.mutate(rng, src, [("return 0;", "return 1;"), ("s32 f", "u32 f"), ("u32 *", "s32 *"), ("do {", "do {\n _m2c_mapped_x;"), ("(s32) &", "&")], rounds=(1,))
    table = {status: rng.choice([0xA4600010, 0xA4300008, 0xBFFFFFFC, 0xA4600010, 0xA4300008, 0xA4600010, 0xA4600010, 0xA4300008, 0xA4600010, 0x80000000, 0xA4600011, 0xC0000000]),
             segment: rng.choice([0xA0000000, 0x80000000, 0xA0000000, 0xA0000000, 0x90000000]), "D_00000000": rng.choice([0] * 20 + [1])}
    for k in list(table):
        if rng.random() < .04:
            del table[k]
    return src, "f" if rng.random() < .97 else "g", asm, rng.choice(["", "", "", "extern u32 D_00000000;"]), table, rng.random() < .9


def applies_args(rng):
    return [case(rng)[2] if rng.random() < .97 else ""]


def py_rewrite(source, name, asm, header, table, flag):
    return module.rewrite(source, name, asm, header, table.get if flag else None)


FUNCTIONS = {"ido_mapped_poll.rewrite": case, "ido_mapped_poll.applies": applies_args}
WRAPPERS = {"ido_mapped_poll.rewrite": py_rewrite}
