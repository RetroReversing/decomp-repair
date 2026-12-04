"""Generators for late_param_narrow (tests/module_diff.py): prologue assembly with stack loads before saved-register copies of `$a1`-`$a3`, and functions
whose word parameter is added into word locals."""
from .wave3_m_common import func

TYPES = ["s32", "u32", "int", "unsigned int", "unsigned", "s16", "f32", "double", "u8", "long long"]


def asm_args(rng):
    lines = []
    frame = rng.choice(["0x30", "48", "0x28", "16"] * 12 + ["08"])
    if rng.random() < .95:
        lines.append(rng.choice(["addiu $sp, $sp, -%s", "addu $sp, $sp, -%s", "addiu $sp,$sp,-%s", "lw $sp, $sp, -%s"]) % frame)
    for _ in range(rng.randint(0, 3)):
        lines.append(rng.choice([f"sw $s{rng.randint(0, 7)}, {rng.choice(['0x10', '8', '4'])}($sp)", "move $s1, $a0", "nop", ".L1:", "glabel foo"]))
    if rng.random() < .85:
        lines.append(rng.choice(["lw $t0, 0x40($sp)", "lw $t0, 0x40($sp)", "lw $t0, 0x40($sp)", "lw $t1, 0x30($sp)", "lbu $t0, 72($sp)", "lw $t0, 0x10($sp)", "lhu $v0, 0x44($sp)"]))
    for _ in range(rng.randint(0, 3)):
        lines.append(rng.choice(["move $s5, $a3", "addu $s4, $a2, $zero", "or $fp, $a1, $zero", "move $s0, $a1", "move $s8, $a2", "addu $s1, $a3, $a3", "move $v0, $a1", "lw $a0, 0($sp)"] + ["move $s5, $a3", "move $s2, $a2"] * 3))
    if rng.random() < .1:
        lines.insert(rng.randint(0, len(lines)), rng.choice(["jal foo", "beqz $a0, .L2", "j .L3"]))
    return "\n".join(f"/* {i * 4:X} */ {l}" if rng.random() < .8 else l for i, l in enumerate(lines)) + ("\n" if rng.random() < .5 else "")


def src_args(rng):
    tys = [rng.choice(TYPES[:5] * 4 + TYPES) for _ in range(rng.randint(4, 5))]
    names = ["a", "b", "c", "step", "e"]
    sig = ", ".join(f"{t} {n}" for t, n in zip(tys, names))
    if rng.random() < .1:
        sig = sig.replace("step", "")
    locs = "".join(f"    {rng.choice(TYPES[:5] * 4 + ['s16'])} {v};\n" for v in ["x", "y", "z"] if rng.random() < .85)
    lines = []
    for _ in range(rng.randint(1, 3)):
        p = rng.choice(["step", "step", "c", "b"])
        v = rng.choice(["x", "y", "z"])
        lines.append("    " + rng.choice([f"{v} = {p} + {v};", f"{v} = {v} + {p};", f"{v} += {p};", f"{v} = {p} + {p};", f"{v} = {p} + w;", f"{p} += {v};"]))
    src = f"void func_80001234({sig}) {{\n{locs}" + "\n".join(lines) + "\n}\n"
    if rng.random() < .1:
        src = "void other(s32 a) { }\n" + src
    return src


def variants(rng):
    return [src_args(rng), "func_80001234" if rng.random() < .97 else "g", asm_args(rng), rng.choice(["mips"] * 20 + ["arm", None])]


def late(rng):
    return [asm_args(rng)]


FUNCTIONS = {"late_param_narrow.variants": variants, "late_param_narrow.late_copies": late}
