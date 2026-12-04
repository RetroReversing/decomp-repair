"""Generators for measured_kmc_list_append (tests/module_diff.py): a list-append function beside the target assembly that proves it."""

SOURCE = '''
#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))
s32 f(void *obj, s32 mode, s32 value) {
    s32 index;
    if (mode == 2) {
        M2C_FIELD(obj, s32 *, 0x14) = (s32) (index + 1);
        index = M2C_FIELD(obj, s32 *, 0x14);
        *(s32 *)((index * 4) + M2C_FIELD(obj, s32 *, 0x1C)) = value;
    }
    return 0;
}'''
TARGET = ['lw $a3, 0x1c($a0)', 'addiu $v0, $zero, 2', 'bne $a1, $v0, 0x28', 'nop',
          'lw $v0, 0x14($a0)', 'addiu $v1, $v0, 1', 'sll $v0, $v0, 2',
          'addu $v0, $v0, $a3', 'sw $v1, 0x14($a0)', 'sw $a2, 0($v0)',
          'jr $ra', 'move $v0, $zero']
SRC_EDITS = [("s32 index;", "s32 index = 0;"), ("0x1C", "0x14"), ("0x1C", "28"), ("mode == 2", "mode == 3"), ("(s32) (index", "(s32)(index"),
             ("(s8 *)(expr) + (offset)", "side_effect()"), ("s32 index", "s32 other"), ("void *obj", "int obj"), ("value", "mode"),
             ("return 0;", "return 1;"), ("0x14", "0x16"), ("f(", "g("), ("index = M2C_FIELD(obj, s32 *, 0x14);", "index = 0;")]
ASM_EDITS = [("0x1c", "28"), ("0x14", "20"), ("addiu $v0, $zero, 2", "addiu $v0, $zero, 3"), ("sw $a2, 0($v0)", "sw $a2, ($v0)"),
             ("sw $a2, 0($v0)", "sw $a2, 4($v0)"), ("0x28", "0x2c"), ("move $v0, $zero", "move $v0, $a0"), ("nop", "sll $zero, $zero, 0"),
             ("0x14", "0x18"), ("$a3", "$a2"), ("jr $ra", "jr $ra "), ("addiu $v1, $v0, 1", "addiu $v1, $v0, 2")]


def args(rng):
    src = SOURCE
    for _ in range(rng.choice([0, 0, 0, 1, 1, 2])):
        old, new = rng.choice(SRC_EDITS)
        src = src.replace(old, new, 1)
    rows = list(TARGET)
    for _ in range(rng.choice([0, 0, 0, 1, 2])):
        old, new = rng.choice(ASM_EDITS)
        k = rng.randrange(len(rows))
        rows[k] = rows[k].replace(old, new, 1)
    if rng.random() < .08:
        rows = rows[:-1]
    if rng.random() < .05:
        rows = []
    out = [["r", line, ""] for line in rows]
    if rng.random() < .1:
        out.insert(rng.randrange(len(out) + 1), ["i", "", ""])
    header = rng.choice(["", "", "", "", "#define index other", "#define M2C_FIELD(a) a", "#undef M2C_FIELD", "#define repair_list 1"])
    return [src, rng.choice(["f"] * 19 + ["g"]), header, out]


FUNCTIONS = {"measured_kmc_list_append.variants": args}
