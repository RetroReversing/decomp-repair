"""Generators for scratch_frame_array: m2c's `u8 sp[N]` plus `#define spNN (*(T *)(sp + 0xNN))` macros and the target's frame assembly."""
from .common import mutate

SOURCE = '''void g(f32 *, s32);
#define sp118 (*(s32 *)(sp + 0x118))
#define sp120 (*(s32 *)(sp + 0x120))
void f(void *arg0) {
    u8 sp[360];
    void *temp_s0;

    temp_s0 = h(arg0);
    g(&sp118, 1);
    k(sp118, sp120);
}
'''
ASM = '''addiu      $sp, $sp, -0x168
sw         $s0, 0x158($sp)
sw         $ra, 0x160($sp)
jal        h
sw         $s1, 0x15c($sp)
addiu      $a0, $sp, 0x118
jal        g
addiu      $a1, $zero, 0x1
lwc1       $f12, 0x118($sp)
lwc1       $f14, 0x120($sp)
jal        k
lw         $ra, 0x160($sp)
addiu      $sp, $sp, 0x168
'''
SRC_EDITS = [("360", "328"), ("360", "0x168"), ("360", "0x148"), ("360", "100"), ("360", "0x3000"), ("360", "0360"), ("s32 *)(sp + 0x120", "s64 *)(sp + 0x120"),
             ("s32 *)(sp + 0x120", "f32 *)(sp + 0x120"), ("s32 *)(sp + 0x118", "float *)(sp + 0x118"), ("s32 *)(sp + 0x118", "f32  *)(sp + 0x118"),
             ("s32 *)(sp + 0x118", "unsigned  int *)(sp + 0x118"), ("0x118", "0x108"), ("0x118", "280"), ("0x120", "0x10C"), ("sp118 (*", "sp0118 (*"),
             ("u8 sp[360]", "u8 sp[360];\n    u8 sp[8]"), ("k(sp118, sp120);", "k(sp118, sp120, sp[3]);"), ("k(sp118, sp120);", "k(sp118, sp + 0x120);"),
             ("g(&sp118, 1);", ""), ("    u8 sp[360];\n", ""), ("u8 sp", "char sp"), ("u8 sp", "unsigned char sp"), ("s32 *)(sp + 0x120", "s32 *)(sp+0x120"),
             ("#define sp120", "#define sp118")]
ASM_EDITS = [("lwc1       $f14, 0x120", "ldc1       $f14, 0x120"), ("lwc1       $f14, 0x120", "lw         $a1, 0x120"), ("lwc1       $f12, 0x118", "lw         $a0, 0x118"),
             ("lwc1       $f12, 0x118", "swc1       $f12, 0x118"), ("0x158", "0x100"), ("0x158", "0x120"), ("0x168", "0x200"), ("0x168", "0x150"), ("addiu      $a0, $sp, 0x118\n", ""),
             ("jal        h", "jalr $t9"), ("jal        h\n", ""), ("0x15c", "0x15a"), ("sw         $s0, 0x158($sp)\n", ""), ("0x118", "0x108"),
             ("jal        k\n", "sw $a0, 0x14($sp)\njal k\n"), ("0x120", "0120"), ("0x158", "0x2100"), ("0x158", "0x110"), ("sw         $s1, 0x15c($sp)", "sdc1 $f20, 0x15c($sp)"),
             ("jal        h\n", "b x\nnop\njal h\n"), ("lwc1       $f14, 0x120($sp)", "lwc1       $f14, 0x120($sp)\nlw $a2, 0x120($sp)")]


def args(rng):
    asm = "" if rng.random() < .02 else mutate(rng, ASM, ASM_EDITS, rounds=(0, 0, 0, 1, 1, 2))
    return [mutate(rng, SOURCE, SRC_EDITS, rounds=(0, 0, 1, 1, 2)), "f" if rng.random() < .95 else "g", asm]


FUNCTIONS = {"scratch_frame_array.variants": args}
