"""Generators for measured_child_slot_update (tests/module_diff.py): the header, source and 28 rows of tests/test_measured_child_slot_update.py
with random offsets and mutations on each guard (flags, symbols, macros, typedefs, rows). `resolve` is a dict (WRAPPERS passes its `.get`)."""
import re

from decomprepair.measured_child_slot_update import variants as _variants

from .common import mutate, test_constants

_C = test_constants("measured_child_slot_update")
HEADER, SOURCE = _C["HEADER"], _C["SOURCE"]
OPS = '''lui $v1, %hi(record)|lw $v1, %lo(record)($v1)|lhu $v0, 30($v1)|lhu $s2, 26($v1)|lbu $a0, 3($v0)|sltiu $v0, $a0, 5|lui $v0, %hi(slots)|lw $v0, %lo(slots)($v0)|lhu $v0, 8($v0)|andi $v0, $v0, 512|move $s0, $s1|lw $s1, 4($s1)|addiu $a1, $zero, 16|jal apply|move $a0, $s1|lw $v0, 92($s1)|sw $s2, 108($v0)|lw $v0, 48($s1)|sw $s2, 108($v0)|lui $a0, %hi(slots)|lw $a0, %lo(slots)($a0)|sh $zero, 12($v0)|sll $v0, $v1, 4|addu $v0, $v0, $v1|sll $v0, $v0, 2|addu $a0, $a0, $v0|addiu $v0, $zero, 4|sh $v0, 10($a0)'''.split("|")

SRC_EDITS = [
    ("apply(child, 16);", "apply(child, 16); other();"), ("* 68", "* 64"), ("< 5U", "< 6U"), ("& 512", "& 256"), ("30)", "31)"), ("26)", "27)"), ("= 4;", "= 5;"),
    ("child = ", "state = "), ("slots +", "other +"), ("extern s32 slots;", ""), ("u16 enabled", "u16 index"), ("void f", "int f"), ("/* c */ ", ""),
    ("enabled == 1", "enabled == 2"), ("M2C_FIELD(node, void **, 4)", "M2C_FIELD(node, void **, 99999)"), ("108", "109"), ("= 0;\n", "= 0; // c\n"),
]
HEADER_EDITS = [
    ("signed int", "volatile int"), ("typedef signed char s8;", "typedef char s8;"), ("typedef unsigned short u16;", "typedef unsigned short int u16;"),
    ("typedef signed short s16;", "typedef short s16;"), ("typedef unsigned char u8;", ""), ("s8;", "s8; typedef s8 s8;"), ("\n#", "\n#define node other\n#"),
    ("typedef signed int s32;", "typedef int s32;\n#undef M2C_FIELD"), ("typedef", "#define __repair_slot 1\ntypedef"),
]
ASM_EDITS = [("lhu $v0, 30($v1)", "lhu $v0, 31($v1)"), ("sltiu $v0, $a0, 5", "sltiu $v0, $a0, 6"), ("sh $v0, 10($a0)", "sh $v0, 12($a0)"),
             ("jal apply", "jal applyx"), ("lw $v0, 48($s1)", "lw $v0, 49($s1)"), ("andi $v0, $v0, 512", "andi $v0, $v0, 0x200"), ("record", "recorx"),
             ("sll $v0, $v0, 2", "sll $v0, $v0, 3"), ("move $s0, $s1", "move $s0, $s2"), ("sh $zero, 12($v0)", "sh $zero, 14($v0)")]


def args(rng):
    source = mutate(rng, SOURCE, SRC_EDITS, rounds=(0,) * 6 + (1, 2))
    header = mutate(rng, HEADER, HEADER_EDITS, rounds=(0,) * 6 + (1, 2))
    ops = list(OPS)
    if rng.random() < .3:
        text = mutate(rng, "\n".join(ops), ASM_EDITS, rounds=(1, 1, 2))
        ops = text.split("\n")
    rows = [('r', op, '') for op in ops]
    if rng.random() < .05:
        rows = rows[:-1]
    flags = rng.choice([["-mgp32"], ["-mabi=32"], ["-mgp32", "-O2"], ["-mabi=64", "-mgp32"], ["-O2"], [], None, ["-mgp32", "-m64"]])
    resolve = {"state": 0x1000, "record": 0x1020}
    k = rng.random()
    if k < .1:
        resolve["record"] = 0x1024
    elif k < .15:
        resolve.pop("state")
    elif k < .2:
        resolve = None
    elif k < .23:
        resolve = {}
    return [source, "f" if rng.random() < .97 else "nope", header, rows, flags, resolve]


def _run(source, name, header, rows, flags, resolve):
    return _variants(source, name, header, rows, flags, None if resolve is None else resolve.get)


FUNCTIONS = {"measured_child_slot_update.variants": args}
WRAPPERS = {"measured_child_slot_update.variants": _run}
