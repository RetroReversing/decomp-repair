"""Generators for measured_indirect_command_records (tests/module_diff.py): `s32 f(s32 arg, void *dest)` writing two command words, calling through a
table in a global and writing two more, with the target's 19-line sequence (plus a prologue) and the candidate's `jalr`/`addiu $a0` rows."""
from .wave3_m_common import NAME

TARGET = ["lw $v0, 60($v1)", "lw $v0, 4($v0)", "jalr $v0", "addiu $a1, $a1, 8", "move $v1, $v0", "move $a1, $v1", "addiu $v1, $v1, 8",
          "lui $a2, 0xC00", "ori $a2, $a2, 0x7FFF", "lui $a0, 0x7C0", "ori $a0, $a0, 0x4E0", "lui $a3, 0x930", "ori $a3, $a3, 0x650",
          "addiu $v0, $v1, 8", "sw $a2, ($a1)", "sw $a0, 4($a1)", "sw $a2, ($v1)", "lw $ra, 0x10($sp)", "sw $a3, 4($v1)"]


def args(rng):
    glob, dest, rec, arg = "gTable", rng.choice(["out", "dest"]), "Rec", rng.choice(["arg", "a0"])
    if rng.random() < .05:
        arg = "__repair_p"
    src = (f"typedef struct {{ int field_0; int field_4; }} {rec};\nextern void *{glob};\n\ns32 {NAME}(s32 {arg}, void *{dest}) {{\n"
           f"    void *first; void *second;\n    (({rec}*){dest})->field_0 = 0x020004E0;\n    (({rec}*){dest})->field_4 = 0x2E0;\n"
           f"    first = M2C_FIELD(M2C_FIELD({glob}, void **, 0x3C), void *(**)(void *), 4)({dest} + 8);\n    second = first + 8;\n"
           "    M2C_FIELD(first, s32 *, 0) = 0x0C007FFF;\n    M2C_FIELD(first, s32 *, 4) = 0x07C004E0;\n    M2C_FIELD(second, s32 *, 4) = 0x09300650;\n"
           "    M2C_FIELD(first, s32 *, 8) = 0x0C007FFF;\n    return second + 8;\n}\n")
    r = rng.random()
    if r < .05:
        src = src.replace("0x2E0", "0x2E1")
    elif r < .1:
        src = src.replace("    void *first;", "    /* c */ void *first;")
    elif r < .13:
        src = src.replace("extern void *gTable;", "")
    left = ["addiu $sp, $sp, -0x18", "sw $ra, 0x10($sp)", f"lui $v1, %hi({glob})", f"lw $v1, %lo({glob})($v1)"] + list(TARGET) + ["jr $ra", "addiu $sp, $sp, 24"]
    if rng.random() < .1:
        left.insert(rng.randint(1, 3), rng.choice(["move $a0, $a1", "lui $a0, 4", "ori $a0, $a0, 1"]))
    if rng.random() < .1:
        left.pop(rng.randrange(4, len(left)))
    right = ["addiu $sp, $sp, -24", "lw $v0, 60($v1)", "lw $v0, 4($v0)", "jalr $v0", "addiu $a0, $a1, 8", "sw $v0, 8($v1)", "addiu $v0, $v1, 16"]
    if rng.random() < .1:
        right[3:5] = ["jalr $v0", "nop"]
    n = rng.choice([max(len(left), 25), 30, 40, 41, 24]) if rng.random() < .3 else max(len(left), len(right))
    rows = []
    for i in range(n):
        l = left[i] if i < len(left) else ""
        r2 = right[i] if i < len(right) else ""
        rows.append([rng.choice([" ", " ", "<", ">", "-"]), l, r2])
    return [src, NAME if rng.random() < .97 else "g", rng.choice([""] * 18 + ["int __repair_cmd;"]), rows]


FUNCTIONS = {"measured_indirect_command_records.variants": args}
