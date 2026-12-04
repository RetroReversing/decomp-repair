"""Generators for stack_fill_drafts (tests/module_diff.py): the three profiles' draft sources and assembly (the module's own tests'),
mutated in the counts, offsets, names and labels the module checks."""
import random

from . import common

C = common.test_constants("stack_fill_drafts")
SOURCE, ASM, ASRC, AASM = C["SOURCE"], C["ASM"], C["ASCENDING_SOURCE"], C["ASCENDING_ASM"]
UNION = ASRC.replace("u8 sp18;", """union {
            unsigned char bytes[40];
            struct { unsigned char pad[24]; u8 value; } view_sp18;
            struct { unsigned char pad[32]; s32 value; } view_unksp20;
        } m2c_initial_frame;""").replace("&sp18", "&m2c_initial_frame.view_sp18.value").replace("&unksp20", "&m2c_initial_frame.view_unksp20.value")
WSRC = """
void f(void) {
    s32 *ptr;
    s32 count;
    ptr = sp;
    count = 4;
    do {
        *ptr = 0;
        count -= 1;
        ptr += 4;
    } while (count != 0);
    do {} while (1 != 0);
}
"""
WASM = """
addiu $sp, $sp, -64
move $v1, $sp
addiu $v0, $zero, 4
.Lfill:
sw $zero, ($v1)
addiu $v0, $v0, -1
bnez $v0, .Lfill
addiu $v1, $v1, 4
addiu $v0, $zero, 1
.Lidle:
bnez $v0, .Lidle
nop
jr $ra
addiu $sp, $sp, 64
"""

SRC_EDITS = [("count = 7", "count = 8"), ("== 0", "!= 0"), ("value", "byte"), ("write_bytes", "other"), ("s8 *cursor", "s8 *cur"), ("cursor -= 1", "cursor -= 2"), ("cursor += 1", "cursor += 2"), ("count -= 1", "count -= 2"),
             ("M2C_FIELD(obj, s32 *, 4)", "M2C_FIELD(obj, s32 *, 5)"), ("16, &head", "17, &head"), ("25) = value", "26) = value"), ("void write_page", "int write_page"), ("(void *obj, s8 value)", "(void *obj, u8 value)"),
             ("count >= 0", "count > 0"), ("&tail", "&head"), ("M2C_UNK head;", "s32 head;"), ("obj", "o"), ("count", "n"), ("cursor", "obj"), ("s32 count;", "s32 count; s32 extra;"),
             ("count = 4", "count = 5"), ("ptr", "count"), ("*ptr = 0", "*ptr = 1"), ("ptr += 4", "ptr += 8"), ("do {} while (1 != 0)", "do {} while (0 != 0)"), ("= sp;", "= sq;"), ("(void)", "(int)"), ("&sp18", "&sp1C"), ("&unksp20", "&unksp24"),
             ("M2C_FIELD(obj, u8 *, 25)", "M2C_FIELD(obj, u8 *, 24)"), ("(s32) cursor", "cursor"), ("write_page(void *obj)", "write_page(void *obj, s32 more)")]
ASM_EDITS = [("addiu $a3, $sp, 24", "addiu $a3, $sp, 28"), ("sw $ra, 40", "sw $ra, 36"), ("-48", "-40"), ("-48", "-56"), ("addiu $v1, $zero, 7", "addiu $v1, $zero, 8"), ("addiu $v0, $sp, 31", "addiu $v0, $sp, 30"), ("addiu $a2, $zero, 16", "addiu $a2, $zero, 17"),
             ("sb $s1, ($v0)", "sb $s1, 0($v0)"), ("beql", "beq"), ("sb $s1, 25($s0)", "sb $s1, 26($s0)"), ("lw $a0, 4($s0)", "lw $a0, 8($s0)"), ("addiu $a0, $sp, 32", "addiu $a0, $sp, 31"), ("addiu $v1, $sp, 24", "addiu $v1, $sp, 25"),
             ("lbu $v0, 25($a1)", "lbu $v0, 24($a1)"), ("slt $v0", "sltu $v0"), ("-40", "-32"), ("addu $a1, $a0, $zero", "move $a1, $a0"), ("sb $v0, 0($v1)", "sb $v0, ($v1)"), ("addiu $v0, $zero, 4", "addiu $v0, $zero, 17"),
             ("bnez $v0, .Lidle", "bnez $v0, .Lfill"), ("-64", "-60"), ("move $v1, $sp", "addu $v1, $sp, $zero"), ("sw $zero, ($v1)", "sw $zero, 0($v1)"), ("nop\n", ""), ("addiu $v1, $v1, 4", "addiu $v1, $v1, 8"), (".Lidle", ".Lfill"),
             ("bnez $v0, .Lfill", "bnez $v1, .Lfill"), ("addiu $v0, $zero, 1", "addiu $v0, $zero, 2")]
HEADERS = ["", "", "", "extern int __repair_fill_buffer;", "extern int __repair_fill_index;", "extern int count;", "int __repair_clear_words;"]


def case(rng):
    k = rng.random()
    if k < .35:
        src, asm, name = SOURCE, ASM, "write_page"
    elif k < .6:
        src, asm, name = ASRC, AASM, "write_page"
    elif k < .75:
        src, asm, name = UNION, AASM, "write_page"
    else:
        src, asm, name = WSRC, WASM, "f"
    src = common.mutate(rng, src, SRC_EDITS, rounds=(0, 0, 0, 0, 1, 1))
    asm = common.mutate(rng, asm, ASM_EDITS, rounds=(0, 0, 0, 0, 1, 1))
    return [src, name if rng.random() < .96 else "g", asm, rng.choice(HEADERS)]


def applies_args(rng):
    return [case(rng)[2] if rng.random() < .97 else ""]


FUNCTIONS = {f"stack_fill_drafts.{f}": case for f in ("rewrite", "rewrite_ascending", "rewrite_word_clear")}
FUNCTIONS.update({f"stack_fill_drafts.{f}": applies_args for f in ("applies", "ascending_applies", "word_clear_applies")})
