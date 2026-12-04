"""Generators for stack_read_retry (tests/module_diff.py): the two listings and drafts of tests/test_stack_read_retry.py with mutations."""
from .common import mutate, test_constants

_C = test_constants("stack_read_retry")
ASM, DRAFT, INLINE, INLINE_DRAFT = (_C[k] for k in ("ASM", "DRAFT", "INLINE", "INLINE_DRAFT"))

ASM_EDITS = [("$a2, $zero, 16", "$a2, $zero, 20"), ("bne $v1, $v0, .Lexit", "beq $v1, $v0, .Lexit"), ("addiu $a3, $sp, 16", "addiu $a3, $sp, 0x10"), ("-40", "-0x28"), ("32($sp)", "0x20($sp)"),
             ("addiu $a2, $zero, 5", "addiu $a2, $zero, 6"), ("jal select_bank\nmove $a1, $zero\nmove $v1", "jal select_bank\naddu $a1, $zero, $zero\nmove $v1"), ("move $s0, $a0", "addu $s0, $a0, $zero"),
             ("jal compare_data", "jal compare_other"), ("addiu $a0, $s0, 20", "addiu $a0, $s0, 0x14"), ("sw $ra, 36($sp)", "sw $ra, 40($sp)"), ("lbu $v0, 2($s0)", "lw $v0, 2($s0)"),
             (".Lexit:", ".Lexit:\n# note"), ("jr $ra", "jr $ra\n/* c */"), ("addiu $a0, $s0, 20", "addiu $a0, $s0, 24"), ("$a2, $zero, 16", "$a2, $zero, 15"), ("addiu $sp, $sp, 40", "addiu $sp, $sp, 44"),
             ("glabel", "glabel"), ("lbu $v0, 2($s0)", "glabel verify\nlbu $v0, 2($s0)"), ("addiu $a3, $sp, 16", "addiu $a3, $sp, 16 # x"), ("addiu $v0, $zero, 3", "addiu $v0, $zero, 4")]
DRAFT_EDITS = [("temp == 3", "temp == 4"), ("bank == 3", "bank == 4"), ("M2C_UNK buf;", "s32 buf;"), ("s32 bank;", ""), ("bank", "temp"), ("select_bank(NULL)", "select_bank(0)"), ("compare_data(input + 20", "compare_data(input + 24"),
               ("input", "p"), ("s32 verify(", "void verify("), ("goto read;", "goto start;"), ("s32 temp;", "s32 temp; s32 extra;"), ("(result == 0)", "(result == 1)"), ("* 2;", "* 3;"),
               ("M2C_FIELD(input, s32 *, 4)", "M2C_FIELD(input, s32 *, 0x4)"), ("compare_data", "compare2"), ("return result;", "return result + 1;"), ("*, 8)", "*, 9)"), ("verify(void *input)", "verify(void *input, s32 b)"),
               ("temp", "__repair_read_temp")]
INLINE_EDITS = [("$a1, $sp, 16", "$a1, $sp, 20"), ("$a1, $a1, 1", "$a1, $a1, 2"), ("addiu $v0, $zero, 4", "addiu $v0, $zero, 3"), ("jal select_bank\nsb $zero, 2($s0)", "jal select_bank\nsb $zero, 3($s0)"),
                ("slti $v0, $a0, 16", "slti $v0, $a0, 0x10"), ("slti $v0, $a0, 16", "slti $v0, $a0, 15"), ("lbu $v0, 0($a1)", "lbu $v0, ($a1)"), ("lbu $v1, 20($v0)", "lbu $v1, 0x14($v0)"), ("move $a0, $zero\n.Lcompare", "nop\n.Lcompare"),
                ("beqz $v1, .Lfirst", "bnez $v1, .Lfirst"), ("bnez $v0, .Lloop", "beqz $v0, .Lloop"), ("addiu $a3, $sp, 16", "addiu $a3, $sp, 20")]
INLINE_DRAFT_EDITS = [("return 4;", "return 3;"), ("goto bytes;", "goto compare;"), ("i >= 16", "i >= 15"), ("u8 buf;", "s32 buf;"), ("s32 second;\n", ""), ("second", "first"), ("select_bank()", "select_bank(1)"),
                      ("input + i", "input - i"), ("*cur", "cur"), ("i = 0;\n    compare", "compare"), ("*, 20)", "*, 21)"), ("= 0U", "= 1U"), ("result = 0;", "result = 1;"), ("s32 i;", "s32 i; s32 j;"),
                      ("compare:", "compare: /* c */"), ("bytes:", "loop:"), ("goto compare;\n            }", "goto compare;\n            } else { y = 1; }")]


def args(rng):
    k = rng.random()
    header = rng.choice(["", "", "", "", "__repair_read_x", "s32 verify(void *);"])
    if k < .5:
        asm = mutate(rng, ASM, ASM_EDITS, rounds=(0, 0, 1, 1, 2))
        src = mutate(rng, DRAFT, DRAFT_EDITS, rounds=(0, 0, 1, 1))
    else:
        asm = mutate(rng, INLINE, INLINE_EDITS, rounds=(0, 0, 1, 1))
        src = mutate(rng, INLINE_DRAFT, INLINE_DRAFT_EDITS, rounds=(0, 0, 1, 1))
    if rng.random() < .35:  # the other listing against this draft
        asm = rng.choice([ASM, INLINE])
    return [src, rng.choice(["verify"] * 14 + ["x"]), asm, header]


def asm_args(rng):
    return [args(rng)[2]]


FUNCTIONS = {
    "stack_read_retry.rewrite": args,
    "stack_read_retry.rewrite_inline": args,
    "stack_read_retry.applies": asm_args,
    "stack_read_retry.inline_applies": asm_args,
}
