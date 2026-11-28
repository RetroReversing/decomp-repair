"""Generators for m2c_undeclared_drafts (tests/module_diff.py): m2c drafts with jump-table reads and stack-frame slots."""
from . import common

TABLES = ["jtbl_80000A18", "jtbl_8001FF00", "jtbl_0", "jtbl_ABC"]
INDEX = ["var_v0", "arg0", "temp_a1 & 3", "(s32) x", "sp10", "i + 1"]
SLOT_TYPES = ["s32", "u8", "s16", "M2C_UNK", "M2C_UNK8", "M2C_UNK16", "M2C_UNK32", "f32", "void *", "struct Foo *", "u32"]
SLOTS = ["sp10", "sp14", "sp68", "unksp10", "sp1C", "spFF", "sp0", "unksp8"]


def read(rng):
    t = rng.choice(TABLES)
    idx = rng.choice(INDEX)
    r = rng.random()
    if r < .75:
        return f"*(({idx} * 4) + &{t})"
    if r < .85:
        return f"*(({idx}) + &{t})"
    if r < .92:
        return f"*(({idx} * 4) + &{t}) + *(({idx} * 4) + &{t})"
    return f"*(({idx} * 4) + &{t}"  # unbalanced


def uses(rng):
    out = []
    for _ in range(rng.randint(0, 5)):
        slot = rng.choice(SLOTS)
        out.append("    " + rng.choice([
            f"var_a0 = {slot};", f"func_80001000(&{slot});", f"{slot} = 5;", f"var_a1 = {slot}[0];", f"var_a2 = sp + 0x{rng.randint(0, 255):X};",
            "x = sp;", f"f(sp + {rng.randint(0, 99)});", f"y = (s32) {slot};", "sp[3] = 1;", f"var_a0 = *(&{slot} + 4);"]))
    return out


def source(rng):
    out = []
    for _ in range(rng.randint(0, 2)):
        out.append(rng.choice(["extern s32 jtbl_1[];", "// comment", "#include \"x.h\"", "int unrelated;"]))
    out.append(rng.choice(["void func_80001000(void) {", "s32 func_80001000(s32 arg0) {", "static void func_80002000(void) {", "void func_80001000(void)\n{"]))
    for _ in range(rng.randint(0, 3)):
        slot = rng.choice(SLOTS)
        ty = rng.choice(SLOT_TYPES)
        arr = rng.choice(["", "", "", "[2]", "[]"])
        out.append(rng.choice(["    ", "    ", "\t"]) + f"{ty} {slot}{arr};" + rng.choice(["", "", " // note"]))
    if rng.random() < .1:
        out.append("    u8 sp[0x40];")
    for _ in range(rng.randint(0, 3)):
        out.append(f"    var_v1 = {read(rng)};")
    out += uses(rng)
    if rng.random() < .3:
        out.append("    " + common.c_text(rng, 3))
    out.append("}")
    if rng.random() < .3:
        out.append("void func_80003000(void) {\n    var_v1 = " + read(rng) + ";\n}")
    return "\n".join(out) + rng.choice(["", "\n"])


ASMS = [None, "", "addiu $sp, $sp, -0x40\nsw $ra, 0x1c($sp)", "addiu\t$sp,$sp,-24", "addiu $sp, $sp, -010", "nop", "addiu $sp, $sp, 8"]


def common_args(rng):
    return [source(rng), rng.choice(["func_80001000"] * 4 + ["func_80002000", "", None, "missing"])]


def table_reads(rng):
    return common_args(rng)


def stack_frame(rng):
    return common_args(rng) + [rng.choice(ASMS)]


def rewrite(rng):
    return common_args(rng) + [rng.choice(ASMS), rng.choice(["", "s32 x;"])]


FUNCTIONS = {"m2c_undeclared_drafts.table_reads": table_reads, "m2c_undeclared_drafts.stack_frame": stack_frame, "m2c_undeclared_drafts.rewrite": rewrite}
