"""Generators for stack_header_buffer (tests/module_diff.py): the module's own test sources (a plain header read and a prefaced one with a
saved register and a delay-slot store) with their assembly, mutated in the offsets, widths, names and prototypes it checks."""
import random

from . import common

C = common.test_constants("stack_header_buffer")
SOURCE, ASM, PSOURCE, PASM = C["SOURCE"], C["ASM"], C["PREFACED_SOURCE"], C["PREFACED_ASM"]

SRC_EDITS = [("read_word(&sp16)", "read_word(&sp14)"), ("read_word(M2C_UNK *); /* extern */", "read_word(M2C_UNK *);"), ("sp16", "sp17"), ("0xA)", "0xB)"), ("s16 *, 8", "s16 *, 9"), ("0xC) =", "0x10) ="),
             ("M2C_UNK sp14;", "s32 sp14;"), ("return 0;", "return 1;"), ("&records", "&other"), ("read_block(M2C_UNK *, M2C_UNK)", "read_block(M2C_UNK *, M2C_UNK, M2C_UNK)"), ("M2C_FIELD", "M2C_FIELD2"),
             ("s32 temporary;", "s32 temporary; s32 more;"), ("refresh()", "refresh(&sp16)"), ("0x12) & 8", "0x12) & 9"), ("decode16(&sp12)", "decode16(&sp13)"), ("u16 decode16(M2C_UNK *);", "u16 decode16(void *);"),
             ("M2C_UNK sp10;", "M2C_UNK sp10; M2C_UNK sp10;"), ("block_read(&sp10, 0xC)", "block_read(&sp10, 12)"), ("block_read(&sp10, 0xC)", "block_read(&sp10, 0xD)"), ("u16 *, 0x14", "u16 *, 0x16"),
             ("s32 *, 0x18", "s16 *, 0x18"), ("temporary = refresh();", "temporary = refresh(); M2C_FIELD(&state, s32 *, 0x1C) = 0;")]
ASM_EDITS = [("22\nlui", "23\nlui"), ("%lo(records + 12)", "%lo(records + 16)"), ("-32", "-16"), ("-32", "-40"), ("sw $ra, 28", "sw $ra, 12"), ("addiu $a1, $zero, 10", "addiu $a1, $zero, 200"), ("sh $v0", "sw $v0"), ("jal read_half", "jal other"),
             ("addu $v0, $zero, $zero", "move $v0, $zero"), ("addu $v0, $zero, $zero", "nop"), ("lw $ra, 28", "lw $ra, 24"), ("addiu $a0, $sp, 16", "addiu $a0, $sp, 17"), ("addiu $a0, $sp, 16", "addiu $a0, $sp, 8"),
             ("records + 8", "records + 9"), ("jr $ra", "jr $a0"), ("%hi", "%lo"), ("-56", "-48"), ("-56", "-64"), ("jal decode16\nsh", "move $s0, $a2\njal decode16\nsh"), ("move $a2, $s0", "move $v0, $s0"),
             ("addiu $a0, $sp, 22", "addiu $a0, $sp, 26"), ("addiu $a1, $zero, 12", "addiu $a1, $zero, 64"), ("lw $s0, 48", "lw $s0, 44"), ("sw $s0, 48($sp)", "sw $s0, 56($sp)"), ("nop\n.Lend", ".Lend"), ("beqz $a2, .Lend", "bnez $a2, .Lend"),
             ("lui $at, %hi(state + 24)", "lui $at, %hi(state + 28)"), ("sh $v0, %lo(state + 20)($at)", "sw $v0, %lo(state + 20)($at)"), ("sw $s0, 48($sp)\n", ""), ("jal block_read", "jal other"), ("addiu $a0, $sp, 20\n", "")]
HEADERS = ["", "", "", "int read_word(void *);", "extern int decode16;", "int block_read(void *);", "extern int __repair_header_bytes;"]


def case(rng):
    prefaced = rng.random() < .5
    src, asm = (PSOURCE, PASM) if prefaced else (SOURCE, ASM)
    src = common.mutate(rng, src, SRC_EDITS, rounds=(0, 0, 0, 0, 1, 1))
    asm = common.mutate(rng, asm, ASM_EDITS, rounds=(0, 0, 0, 0, 1, 1))
    name = ("f" if prefaced else "read_header") if rng.random() < .96 else "g"
    return [src, name, asm, rng.choice(HEADERS)]


def applies_args(rng):
    return [case(rng)[2] if rng.random() < .97 else ""]


FUNCTIONS = {"stack_header_buffer.rewrite": case, "stack_header_buffer.applies": applies_args}
