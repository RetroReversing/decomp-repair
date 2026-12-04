"""Generators for prologue_save_fence (tests/module_diff.py): assembly that opens with a frame and saves, and C bodies."""
from . import common
from .wave3_m_common import func

SAVES = ["sw $ra, 0x1c($sp)", "sw $fp, 0x18($sp)", "sw $s0, 0x14($sp)", "sd $s1, 8($sp)", "swc1 $f20, 0x10($sp)", "sw $s8, 4($sp)",
         "sw $s4,0x20($sp)", "sw $a0, 0x30($sp)", "sw $s9, 4($sp)"]
OTHER = ["move $s4, $zero", "lui $v0, 0x8001", "li $v0, -1", "lw $a0, 4($a1)", "jal func_80001000", "nop", "jr $ra"]


def asm(rng):
    lines = []
    if rng.random() < .9:
        lines.append(rng.choice(["glabel func_80001234", "nonmatching func_80001234 0x40"]))
    if rng.random() < .3:
        lines.append(rng.choice(["/* 1234 80001234 27BDFFD0 */", "/* a */  "]) + "  addiu $sp, $sp, -0x30")
    else:
        lines.append(rng.choice(["addiu $sp, $sp, -0x30", "addiu $sp,$sp,-8", "addiu $sp, $sp, 0x30", "addu $sp, $sp, -4", "  addiu  $sp , $sp , -0x28 # frame"]))
    for _ in range(rng.choice([0, 1, 2, 3, 3, 4, 5, 6])):
        lines.append(rng.choice(SAVES[:6] if rng.random() < .85 else SAVES))
    for _ in range(rng.randint(0, 3)):
        lines.append(rng.choice(OTHER + SAVES))
    sep = rng.choice(["\n", "\n", "\r\n", "\x0b"])
    return sep.join(("    " if rng.random() < .5 else "") + l for l in lines)


def variants(rng):
    body = ["    " + common.c_text(rng, 3) for _ in range(rng.randint(0, 3))]
    if rng.random() < .5:
        body = [rng.choice(["    s32 a;", "    f32 x;"]), "    u8 b;"][:rng.randint(0, 2)] + body
    if rng.random() < .2:
        body.insert(rng.randint(0, len(body)), rng.choice(["    do { } while (0);", "    do {} while(0);", "  do\n{\n}\nwhile (0);"]))
    name = "func_80001234" if rng.random() < .95 else "missing"
    return [func(rng, "\n".join(body)), name, asm(rng) if rng.random() < .97 else ""]


def saves(rng):
    return [asm(rng)]


FUNCTIONS = {"prologue_save_fence.variants": variants, "prologue_save_fence.saves_together": saves}
