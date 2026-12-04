"""Generators for stack_gap_padding (tests/module_diff.py): m2c `spNN` locals and MIPS assembly whose frame has an unexplained gap."""
from .common import mutate

SOURCE = '''s32 f(s32 arg0, M2C_UNK arg1) {
    s32 sp60;
    s32 temp_s0;
    void *temp_v0_2;

    g();
    temp_s0 = h(arg0);
    sp60 = temp_s0;
    k(arg1, &sp60, temp_s0);
    return temp_s0;
}
'''
ASM = '''addiu      $sp, $sp, -0x80
sw         $s0, 0x68($sp)
sw         $s4, 0x78($sp)
sw         $ra, 0x7C($sp)
jal        g
sw         $s1, 0x6c($sp)
jal        h
sw         $s2, 0x60($sp)
addiu      $a1, $sp, 0x60
jal        k
lw         $ra, 0x7C($sp)
addiu      $sp, $sp, 0x80
'''
SRC_EDITS = [("sp60", "sp5C"), ("sp60", "sp0"), ("sp60", "sp1000"), ("s32 sp60;", "s32 sp60[4];"), ("void *temp_v0_2;", "void *temp_v0_2;\n    volatile s32 z;"),
             ("s32 temp_s0;", "s32 pad;"), ("s32 sp60;\n", ""), ("g();", "g(); /* x */"), ("    s32 sp60;\n", "    s32 sp60;\n    u8 sp70;\n")]
ASM_EDITS = [("0x60", "0x5C"), ("0x68", "0x64"), ("0x80", "0x40"), ("0x80", "0x500"), ("jal        g\n", "sw         $a0, 0x10($sp)\nsw         $a1, 0x14($sp)\njal        g\n"),
             ("jal        g\n", "b          x\nnop\n"), ("addiu      $a1, $sp, 0x60\n", ""), ("0x60", "0x00"), ("0x60", "060"), ("0x7C", "124"), ("sw         $s4, 0x78($sp)\n", ""),
             ("jal        g\n", ""), ("0x60", "0x12"), ("sw         $s0, 0x68($sp)", "swc1       $f20, 0x68($sp)"), ("jal        h\n", "jalr $t9\n"),
             ("addiu      $sp, $sp, -0x80\n", "")]


def asm_text(rng):
    k = rng.random()
    if k < .04:
        return ""
    return mutate(rng, ASM, ASM_EDITS, rounds=(0, 0, 1, 1, 2, 3))


def args(rng):
    src = mutate(rng, SOURCE, SRC_EDITS, rounds=(0, 0, 0, 1, 2))
    return [src, "f" if rng.random() < .95 else "g", asm_text(rng)]


def body_args(rng):
    return [mutate(rng, SOURCE, SRC_EDITS, rounds=(0, 0, 1)), asm_text(rng) if rng.random() < .95 else None]


def area_args(rng):
    return [asm_text(rng), rng.choice([0, 8, 16, 0x20, 0x60, 0x70, 0x100])]


def pro_args(rng):
    return [asm_text(rng)]


FUNCTIONS = {"stack_gap_padding.variants": args, "stack_gap_padding.gap": body_args,
             "stack_gap_padding.argument_area": area_args, "stack_gap_padding.prologue": pro_args}
