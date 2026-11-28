"""Generators for loaded_pointee_width (tests/module_diff.py): word reads through a loaded pointer, with the target's assembly."""
from . import common

OPS = ["lw $v0, 0x14($a0)", "lbu $s1, 0($v0)", "lb $s1, 0($v0)", "lhu $t0, 0x0($v0)", "lh $t1, ($v0)", "addu $v0, $v0, $a1", "addiu $a0, $a0, 4",
       "sw $v0, 8($sp)", "lw $ra, 0x1c($sp)", "move $v1, $v0", "jal func_80001000", "nop", "beqz $v0, .L1", ".L1:", "lbu $t2, 0($v1)", "lw $v1, 0($v0)",
       "addu $a2, $v0, $a1", "/* 10 */ lbu $s2, 0($a2)", "lw $sp, 4($a0)", "lbu $s1, 0x4($v0)", "daddu $v0, $a1, $v0", "mtc1 $v0, $f0", "lhu $s3, 0x0($v1)"]


def asm(rng):
    if rng.random() < .6:
        reg = rng.choice(["$v0", "$v1", "$a2"])
        lines = [f"lw {reg}, 0x14($a0)"]
        for _ in range(rng.randint(0, 3)):
            lines.append(rng.choice(OPS[5:] + [f"addu {reg}, {reg}, $a1", f"addiu $t9, $t9, 1"]))
        lines.append(f"{rng.choice(['lbu', 'lb', 'lhu', 'lh', 'lw'])} $s1, {rng.choice(['0', '0x0', ''])}({reg})")
        return "\n".join(lines)
    return "\n".join(rng.choice(OPS) for _ in range(rng.randint(0, 9))) if rng.random() < .93 else ""


def source(rng):
    ind = "    "
    out = ["s32 f(u8 *rec, s32 i) {", ind + "s32 n;"]
    forms = ["*((s32 *) (*((s32 *) (rec + 0x14))))", "*(s32 *)(*(s32 *)(rec + 0x14) + i)", "*(u32 *)*(s32 *)rec", "*(int *)(*(int *)rec)", "*(s32 *)rec",
             "*(s32 *)(*(s16 *)rec)", "2 * *(s32 *)*(s32 *)rec", "(x) * *(s32 *)*(s32 *)rec", "*(s32 *) (*"]
    for _ in range(rng.randint(1, 4)):
        out.append(rng.choice([f"{ind}n = {{}};", f"{ind}if ({{}} != 0) {{{{ n = 1; }}}}", f"{ind}return {{}};", f"{ind}n += {{}};", f"{ind}g({{}});"]).format(rng.choice(forms[:4] * 3 + forms)))
        if rng.random() < .1:
            out.append(common.c_text(rng, 3))
    out.append("}")
    return "\n".join(out)


def variants(rng):
    return [source(rng), rng.choice(["f"] * 19 + ["g"]), asm(rng)]


FUNCTIONS = {"loaded_pointee_width.variants": variants}
