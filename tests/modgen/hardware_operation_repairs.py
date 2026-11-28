"""Generators for hardware_operation_repairs (tests/module_diff.py): m2c drafts with M2C_BREAK(9) and asm with break 9."""
from . import common

ASM = ["break 9", "break 9", "break 0x9", "break 0x9", "break 0x09", "break 10", "breakpoint 9", "  break   0x0009 ", "nop\nbreak 9\njr $ra", "addiu $sp, $sp, -8",
       "xbreak 9", "break 0x90", ""]
BREAKS = ["M2C_BREAK(9);", "M2C_BREAK( 0x9u );", "M2C_BREAK(0x09U) ;", "M2C_BREAK(10);", "M2C_BREAK (9)\n;", "/* M2C_BREAK(9); */", "XM2C_BREAK(9);",
          '"M2C_BREAK(9);"', "M2C_BREAK(0x90);", "__builtin_mips_debug_break();"]


def func(rng, name):
    lines = []
    for _ in range(rng.randint(0, 4)):
        lines.append("    " + (rng.choice(BREAKS[:3] * 3 + BREAKS) if rng.random() < .6 else common.c_text(rng, 4)))
    return f"void {name}(s32 arg0) {{\n" + "\n".join(lines) + "\n}\n"


def source(rng):
    out = []
    if rng.random() < .06:
        out.append(rng.choice(["#define M2C_BREAK(x) 0", "  # define M2C_BREAK 1", "#define M2C_BREAKS 1"]))
    if rng.random() < .1:
        out.append("// #define M2C_BREAK 1")
    out.append(func(rng, "func_80001000"))
    if rng.random() < .3:
        out.append(func(rng, "func_80002000"))
    return "\n".join(out)


def variants(rng):
    return [source(rng), rng.choice(["func_80001000"] * 6 + ["func_80002000", "missing"]), rng.choice(["mips"] * 8 + ["arm", "", "MIPS"]), rng.choice(ASM)]


def hints(rng):
    src = source(rng) if rng.random() < .7 else rng.choice(["", "__builtin_mips_debug_break();", "/* __builtin_mips_debug_break */ x;"])
    rows = None
    if rng.random() < .8:
        rows = []
        for _ in range(rng.randint(0, 4)):
            r = [rng.choice(["<", ">", "|", "<<", ""]), rng.choice(["nop", "b 0x10", "beq a,b", "j foo", "addiu a0, a0, 1", "  ", "", "\tbne x", "lw v0", "nopx"]),
                 rng.choice(["", "x", "1"])]
            if rng.random() < .15:
                r = r[:2]
            rows.append(r)
    return [src, rng.choice(ASM), rng.choice(["mips"] * 8 + ["arm", ""]), rows]


FUNCTIONS = {"hardware_operation_repairs.variants": variants, "hardware_operation_repairs.hints": hints}
