"""Generators for dead_stack_clear_array (tests/module_diff.py): assembly with zero stores to stack slots interleaved with record stores, and C with a volatile scaffold."""
from .common import mutate

ASM = '''glabel f
/* 0 */  addiu      $sp, $sp, -0x30
/* 4 */  sw         $ra, 0x28($sp)
/* 8 */  sw         $zero, 0x14($sp)
/* C */  jal        g
/* 10 */  nop
/* 14 */  addiu      $v0, $zero, 0xFF
/* 18 */  lui        $at, %hi(D_A)
/* 1C */  sb         $v0, %lo(D_A)($at)
/* 20 */  lui        $v0, %hi(D_B)
/* 24 */  lw         $v0, %lo(D_B)($v0)
/* 28 */  sh         $zero, 0x20($sp)
/* 2C */  sw         $zero, 0xC4($v0)
/* 30 */  sh         $zero, 0x22($sp)
/* 34 */  sw         $zero, 0xC8($v0)
/* 38 */  sh         $zero, 0x24($sp)
/* 3C */  sw         $zero, 0xCC($v0)
/* 40 */  lw         $ra, 0x28($sp)
/* 44 */  jr         $ra
/* 48 */  addiu      $sp, $sp, 0x30
endlabel f
'''
SOURCE = '''extern void *D_B;
extern s8 D_A;
void f(void)
{
  volatile unsigned char pad;
  g(1);
  D_A = 0xFF;
  *((s32 *) (((char *) D_B) + 0xC4)) = 0;
  *((s32 *) (((char *) D_B) + 0xC8)) = 0;
  *((s32 *) (((char *) D_B) + 0xCC)) = 0;
}
'''
ASM_EDITS = [("sh         $zero, 0x22($sp)", "sh         $zero, 0x26($sp)"), ("sh         $zero, 0x24($sp)", "sw         $zero, 0x24($sp)"), ("/* C */  jal        g", "/* C */  jalr       $t9"),
             ("sh         $zero, 0x24($sp)\n", ""), ("sh         $zero, 0x22($sp)\n", ""), ("sh         $zero, 0x20($sp)", "sh         $zero, 0x020($sp)"),
             ("sh         $zero, 0x20($sp)", "sh         $zero, -0x20($sp)"), ("sh         $zero, 0x20($sp)", "sh         $t0, 0x20($sp)"), ("sh         $zero, 0x20($sp)", "sh $zero,0x20($sp) # c"),
             ("sh         $zero, 0x20($sp)", "sh         $zero, %lo(x)($sp)"), ("sw         $zero, 0xCC($v0)\n", ""), ("sw         $zero, 0xC8($v0)\n", ""),
             ("/* C */  jal        g\n/* 10 */  nop\n", ""), ("sh         $zero, 0x24($sp)", "sh         $zero, 0x28($sp)"), ("sb         $v0, %lo(D_A)($at)", "sb         $zero, 0x30($sp)"),
             ("/* 4 */", "/* 4 "), ("sh         $zero, 0x22($sp)", "sh         $zero, 0x22($s0)"), ("sh         $zero, 0x22($sp)", "sh         $zero, 0x22($sp)\nsh $zero, 0x22($sp)")]
SRC_EDITS = [("  volatile unsigned char pad;\n", "  s32 x;\n"), ("  volatile unsigned char pad;\n", ""), ("  volatile unsigned char pad;\n", "  volatile s16 pad;\n  s32 y;\n"), ("g(1);", "g(sp);"),
             ("void f(void)", "void f(void) /* asm */"), ("  D_A = 0xFF;\n", ""), ("extern s8 D_A;\n", ""), ("  *((s32 *) (((char *) D_B) + 0xCC)) = 0;\n", ""),
             ("  g(1);", "  g(pad);"), ("  *((s32 *) (((char *) D_B) + 0xC8)) = 0;", "  x = 0;\n  *((s32 *) (((char *) D_B) + 0xC8)) = 0;"), ("void f(void)\n{", "void f(void)\n{\n  asm(\"nop\");"),
             ("  g(1);", "  g(1);\n  p->f = 1;\n  q[2] = 3;"), ("extern void *D_B;", "extern void *D_B, D_C;"), ("{\n", "{\n  s32 a;\n  s32 b;\n"), ("  D_A = 0xFF;", "  D_A == 1;")]


def args(rng):
    asm = mutate(rng, ASM, ASM_EDITS, rounds=(0, 0, 0, 1, 1, 2))
    if rng.random() < .03:
        asm = ""
    return [mutate(rng, SOURCE, SRC_EDITS, rounds=(0, 0, 0, 1, 2)), "f" if rng.random() < .95 else "g", asm]


def clears_args(rng):
    return [mutate(rng, ASM, ASM_EDITS, rounds=(0, 0, 1, 2, 3))]


FUNCTIONS = {"dead_stack_clear_array.variants": args, "dead_stack_clear_array.clears": clears_args}
