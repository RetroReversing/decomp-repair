"""Generators for ido_switch_reply (tests/module_diff.py): the test file's draft and spimdisasm listing (the module's own sources), mutated
in the offsets, sizes, names and layout that the module checks."""
import random

from . import common

C = common.test_constants("ido_switch_reply")
SOURCE, RAW = C["SOURCE"], C["ASM"]

SRC_EDITS = [("0x20,", "0x1C,"), ("0x20,", "0x22,"), ("sp26", "sp25"), ("sp24 = saved->code", "sp24 = saved->other"), ("-6", "-7"), ("-8", "-9"), ("goto block_7;", "return 0;"), ("sp2C == 2", "sp2C == 3"),
             ("send_reply(&sp20, 0x20, 3)", "other(&sp20, 0x20, 3)"), ("read_reply((s32) arg->kind", "read_reply((s32) saved->kind"), ("dispatch(Request *arg)", "dispatch(Request *other)"), ("M2C_UNK sp20;", "M2C_UNK sp21;"),
             ("sp1C", "sp1D"), ("selector = arg->kind", "selector = arg->mode"), ("u8 sp24;", "u8 sp25;"), ("next - 0", "next"), ("sp1C - 4", "sp1C - 8"), ("s16 sp26;", "s32 sp26;"), ("case 1:", "case 2:"), ("return 0;\n    case", "return 1;\n    case")]
ASM_EDITS = [("-0x48", "-0x38"), ("-0x48", "-0x58"), ("lw $t5", "lhu $t5"), ("0x20($sp)\njal", "0x24($sp)\njal"), ("0x26($sp)", "0x25($sp)"), ("0x24($sp)", "0x28($sp)"), ("0x2C($sp)", "0x30($sp)"), ("addiu $a1, $zero, 0x20", "addiu $a1, $zero, 0x24"),
             ("addiu $a2, $zero, 3", "addiu $a2, $zero, 5"), ("addiu $a2, $zero, 4", "addiu $a2, $zero, 6"), ("-6", "-7"), ("jal read_reply", "jal other"), ("jal send_reply", "jal other"), ("addiu $at, $zero, 2", "addiu $at, $zero, 3"), ("addiu $t6, $zero, 7", "addiu $t6, $zero, 8"),
             ("sh $zero", "sw $zero"), ("lbu $t4, 9($t3)", "lbu $t4, 9($t5)"), ("addiu $a0, $sp, 0x20", "addiu $a0, $sp, 0x10"), ("0x20", "0x10"), ("0x20", "0x80"), ("nop\n", "")]
HEADERS = ["", "", "", "extern int sp2C;", "typedef int sp2C;", "extern int other;"]


def listing(raw):
    return "\n".join(f"/* {i*4:04X} {0x80100000+i*4:08X} 00000000 */ {row}" for i, row in enumerate(raw.strip().splitlines()))


def case(rng):
    src = common.mutate(rng, SOURCE, SRC_EDITS, rounds=(0, 0, 0, 1, 1, 2))
    raw = common.mutate(rng, RAW, ASM_EDITS, rounds=(0, 0, 0, 1, 1, 2))
    asm = listing(raw) if rng.random() < .92 else raw
    return [src, "dispatch" if rng.random() < .96 else "other", asm, rng.choice(HEADERS)]


def applies_args(rng):
    return [case(rng)[2]]


FUNCTIONS = {"ido_switch_reply.rewrite": case, "ido_switch_reply.applies": applies_args}
