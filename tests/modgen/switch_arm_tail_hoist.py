"""Generators for switch_arm_tail_hoist: shared_exit and variants."""
from . import common

NAMES = ["func_80001000", "dispatch", "f"]

GOOD_ASM = """\
    beqz $v1, .L80000200
    slti $v0, $v1, 0x407
    addiu $v1, $v0, -0x1
    sltiu $v0, $v1, 0x419
    beqz $v0, .L80000200
    jr $v0
"""

BAD_ASM = """\
    beqz $v1, .L80000200
    sltiu $v0, $v1, 0x419
    nop
    nop
    beqz $v0, .L80000200
"""


def source(rng, name):
    lines = [f"void {name}(Ent *e) {{", "    s32 i;", "    do {"]
    n_sw = rng.randint(1, 5)
    for k in range(n_sw):
        step = rng.choice(["i += 1;", "i += 2;", "return;", ""])
        lbl = f"block_{k}" if rng.random() < 0.65 else None
        extra_goto = f"    goto {lbl};" if (lbl and rng.random() < 0.1) else ""
        lines.append("        if (e->kind != 0) {")
        lines.append("            switch (e->kind) {")
        lines.append("            case 2:")
        lines.append("                two(e);")
        if rng.random() < 0.85:
            lines.append(f"                {step}")
        lines.append("                break;")
        lines.append("            case 4: case 104: break;")
        if lbl:
            lines.append("            case 418:")
            lines.append("                last(e);")
            if rng.random() < 0.15:
                lines.append(f"                {step}")
            lines.append(f"                goto {lbl};")
        if rng.random() < 0.08:
            lines.append("            default: break;")
        if rng.random() < 0.08:
            lines.append("            for (;;) { break; }")
        lines.append("            }")
        lines.append("        } else {")
        if lbl:
            lines.append(f"{lbl}:")
        lines.append(f"            {step}")
        lines.append("        }")
        if extra_goto:
            lines.append(extra_goto)
    lines.append("        e++;")
    lines.append("    } while (i != 100);")
    if rng.random() < 0.1:
        lines.append("    " + common.c_text(rng, 2).replace("\n", " "))
    lines.append("}")
    return "\n".join(lines) + "\n"


def gen_shared_exit(rng):
    return [rng.choice([GOOD_ASM, GOOD_ASM.replace(".L80000200", ".L1", 1), BAD_ASM, "    /* c */ beqz $v0, .L1\n    sltiu $v0, $a0, 3\n    bnel $v0, $zero, .L1\n", "", None])]


def gen_variants(rng):
    name = rng.choice(NAMES)
    fn = name if rng.random() < 0.92 else "other"
    asm = rng.choice([GOOD_ASM, GOOD_ASM, BAD_ASM, "", None])
    return [source(rng, fn), name, asm]


FUNCTIONS = {
    "switch_arm_tail_hoist.shared_exit": gen_shared_exit,
    "switch_arm_tail_hoist.variants": gen_variants,
}
