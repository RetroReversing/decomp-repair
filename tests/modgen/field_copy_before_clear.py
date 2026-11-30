"""Generators for field_copy_before_clear: the module test's source and measured rows, mutated (offsets, callee, record clear,
casts, qualifiers) and with edited rows (dropped, other registers, shuffled)."""
from decomprepair.field_copy_before_clear import variants

from . import common

C = common.test_constants("field_copy_before_clear")
SOURCE = C["SOURCE"]
ROWS = [
    (' ', 'sw $zero, 12($s2)', 'sw $zero, 12($s2)'),
    ('o', '', 'sw $zero, 20($s2)'),
    (' ', 'lwc1 $f0, 4($a1)', 'lwc1 $f0, 4($a1)'),
    (' ', 'move $a0, $s2', 'move $a0, $s2'),
    (' ', 'addiu $a1, $zero, 7', 'addiu $a1, $zero, 7'),
    ('o', 'sw $zero, 20($s2)', ''),
    (' ', 'jal send', 'jal send'),
    (' ', 'swc1 $f0, 16($s2)', 'swc1 $f0, 16($s2)'),
]
RECORD = "    *((float *) (((char *) dest) + 12)) = 0.0f;\n"
SRC_EDITS = [
    ("send(dest, 7)", "send(dest, 8)"), ("send(dest, 7)", "send(input, 7)"), ("send(dest, 7)", "other(dest, 7)"), ("dest) + 20", "dest) + 16"),
    ("input) + 4", "dest) + 4"), ("input) + 4", "input) + 8"), ("dest) + 12", "dest) + 14"), ("(float) (", "(f32) ("), ("(float *)", "(f32 *)"),
    ("0.0f;\n    *((float *) (((char *) dest) + 20)) = 0.0f", "0.0f;\n    reset.word = 0;\n    *((float *) (((char *) dest) + 20)) = reset.value"),
    ("{\n", "{\n    union { unsigned word; float value; } reset;\n"), ("{\n", "{\n    int repair_field_snapshot;\n"), ("send(dest, 7);", "/* c */ send(dest, 7);"),
    ("send(dest, 7);", "send(dest, 7); // c"), ("    send", "    x = 1;\n    send"), ("(float) (", "(float)("), ("0.0f", "0.0F"), ("prepare", "other"),
    ("{\n", "{\n    #define send other\n"), ("= 0.0f;", "= 0.0f; /* x */"), ("    *((float *) (((char *) dest) + 20))", "    if (x)\n    *((float *) (((char *) dest) + 20))"),
    ("    *((float *) (((char *) dest) + 20)) = 0.0f;\n", "    *((float *) (((char *) dest) + 20)) = 0.0f;\n" + RECORD),
    ("send(dest, 7)", "send(dest, 0x7)"), ("char *input", "float *input"),
]
HEADERS = ["", "", "", "", "", "typedef volatile f32 g;", "#define send other", "#define dest d", "typedef int x;", "#include <a.h>"]
ROW_EDITS = [
    lambda r: r[1:], lambda r: r[:-1], lambda r: [(k, a.replace("$s2", "$s3"), b.replace("$s2", "$s3")) for k, a, b in r],
    lambda r: [(k, a.replace("20", "12"), b.replace("20", "12")) for k, a, b in r], lambda r: [(k, a.replace("16(", "20("), b.replace("16(", "20(")) for k, a, b in r],
    lambda r: [(k, a.replace("jal send", "jal recv"), b.replace("jal send", "jal recv")) for k, a, b in r], lambda r: r[:2] + r[3:4] + r[2:3] + r[4:],
    lambda r: [(k, a.replace("$f0", "$f2"), b) for k, a, b in r[7:]] and r[:7] + [(k, a.replace("$f0", "$f2"), b.replace("$f0", "$f2")) for k, a, b in r[7:]],
    lambda r: [(k, a.replace("$a1, $zero, 7", "$a1, $zero, 9"), b) for k, a, b in r[4:5]] and r[:4] + [(k, a.replace("7", "9"), b) for k, a, b in r[4:5]] + r[5:],
    lambda r: [(" ", "nop", "nop")] + r, lambda r: r[1:] + r[:1], lambda r: [(k, a.replace("4($a1)", "12($a1)"), b.replace("4($a1)", "12($a1)")) for k, a, b in r],
    lambda r: [(k, a.replace("$a1)", "$s2)"), b.replace("$a1)", "$s2)")) for k, a, b in r], lambda r: r[:5] + [("o", "sw $zero, 20($s2)", "x")] + r[6:],
    lambda r: [(k, a.replace("12(", "0x0c("), b.replace("12(", "0x0c(")) for k, a, b in r], lambda r: r[:3] + [(k, "move $a0, $s1", "move $a0, $s1") for k, a, b in r[3:4]] + r[4:],
    lambda r: [(k, a.replace("7", "0x99999999999999999999999999999999999999999"), b.replace("7", "0x99999999999999999999999999999999999999999")) for k, a, b in r[4:5]] and r,
]


def args(rng):
    src = common.mutate(rng, SOURCE, SRC_EDITS)
    rows = [tuple(r) for r in ROWS]
    for _ in range(rng.choice([0, 0, 0, 0, 1, 1, 2])):
        rows = rng.choice(ROW_EDITS)(rows)
    return [src, rng.choice(["prepare"] * 14 + ["nope"]), [list(r) for r in rows], rng.choice(HEADERS)]


def run(source, name, rows, header):
    return variants(source, name, [tuple(r) for r in rows], header=header)


FUNCTIONS = {"field_copy_before_clear.variants": args}
WRAPPERS = {"field_copy_before_clear.variants": run}
