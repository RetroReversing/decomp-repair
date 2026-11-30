"""Generators for conditional_field_subtract: the module test's source and its measured rows, mutated (offsets, flag, global, extra uses,
escapes) and with edited rows (dropped, other registers/offsets/flags)."""
from decomprepair.conditional_field_subtract import variants

from . import common

C = common.test_constants("conditional_field_subtract")
SOURCE = C["SOURCE"]
ROWS = [
    (' ', 'lwc1 $f26, 0x48($s1)', 'lwc1 $f26, 0x48($s1)'),
    (' ', 'lui $at, %hi(balance)', 'lui $at, %hi(balance)'),
    (' ', 'lwc1 $f0, %lo(balance)($at)', 'lwc1 $f0, %lo(balance)($at)'),
    (' ', 'sub.s $f0, $f0, $f26', 'sub.s $f0, $f0, $f26'),
    (' ', 'lbu $v0, %lo(active)($v0)', 'lbu $v0, %lo(active)($v0)'),
    ('r', 'lwc1 $f26, 0x48($s1)', 'lwc1 $f2, 0x48($s1)'),
    (' ', 'bnel $v0, $zero, 0x28', 'bnel $v0, $zero, 0x28'),
    ('r', 'add.s $f26, $f26, $f26', 'add.s $f2, $f2, $f2'),
    (' ', 'lui $at, %hi(balance)', 'lui $at, %hi(balance)'),
    (' ', 'lwc1 $f0, %lo(balance)($at)', 'lwc1 $f0, %lo(balance)($at)'),
    ('r', 'sub.s $f0, $f0, $f26', 'sub.s $f0, $f0, $f2'),
]
EDITS = [
    ("0x48", "0x4C"), ("0x48", "0x4c"), ("active != 0", "enabled != 0"), ("balance -= value;", "total -= value;"), ("saved *= 2.0f;", "saved *= 3.0f;"),
    ("value *= 2.0f;", "value *= 2.0F;"), ("balance -= value;", "balance -= value;\n    report(saved);"), ("balance -= value;", "balance -= value;\n    report(value);"),
    ("balance -= saved;", "balance -= saved;\n    keep(&saved);"), ("f32 saved;", "float saved;"), ("f32 value;", "int value;"), ("    if (active", "    value = 0;\n    if (active"),
    ("    balance -= value;", "    other = 0;\n    balance -= value;"), ("    balance -= value;", "    value = 0;\n    balance -= value;"), ("extern f32", "extern volatile f32"),
    ("{\n    f32 saved;", "{\n    int q;\n    f32 saved;"), ("value *= 2.0f;", "value *= 2.0f; value = 1.0f;"), ("saved = ", "saved  =  "), ("balance -= saved;", "balance -= saved; /* c */"),
    ("    balance -= value;", "    balance -= value; saved = 1.0f;"), ("    value =", "    saved = 1.0f;\n    value ="),
]
HEADERS = ["", "", "", "", "typedef volatile f32 g;", "typedef volatile float f32;", "#define saved 1", "#define value 2", "volatile f32 x;", "extern f32 saved;"]
ROW_EDITS = [
    lambda r: r[4:], lambda r: r[:-1], lambda r: [(k, a.replace("0x48", "0x4c"), b.replace("0x48", "0x4c")) for k, a, b in r[:1]] + r[1:],
    lambda r: [(k, a.replace("0x48", "0x4c"), b.replace("0x48", "0x4c")) for k, a, b in r[5:6]] and r[:5] + [(r[5][0], r[5][1].replace("0x48", "0x4c"), r[5][2])] + r[6:],
    lambda r: [(k, a.replace("balance", "other"), b.replace("balance", "other")) for k, a, b in r[8:]] and r[:8] + [(k, a.replace("balance", "other"), b.replace("balance", "other")) for k, a, b in r[8:]],
    lambda r: [(k, a.replace("balance", "other"), b.replace("balance", "other")) for k, a, b in r], lambda r: [(k, a.replace("active", "enabled"), b.replace("active", "enabled")) for k, a, b in r],
    lambda r: [(k, a.replace("$f26", "$f24"), b) for k, a, b in r[:4]] + r[4:], lambda r: [(k, a, b.replace("$f2", "$f4")) for k, a, b in r],
    lambda r: [(k, a.replace("bnel", "beql"), b) for k, a, b in r], lambda r: [(k, a.replace("$v0", "$v1"), b) for k, a, b in r[4:5]] + r[:4] + r[5:],
    lambda r: [(k, a, b) for k, a, b in r if a != "nop"], lambda r: [(" ", "nop", "nop")] * 2 + r, lambda r: r[:5] + [(" ", "nop", "nop")] + r[5:],
    lambda r: [("i", "", "nop")] + r, lambda r: r[:7] + [(" ", "nop", "nop")] + r[7:], lambda r: [(k, a, b.replace("add.s $f2, $f2, $f2", "add.s $f2, $f2, $f4")) for k, a, b in r],
    lambda r: [(k, a, b.replace("sub.s $f0, $f0, $f2", "sub.s $f0, $f0, $f4")) for k, a, b in r], lambda r: [(k, a.replace("$f26", "$f2"), b) for k, a, b in r],
    lambda r: [(k, a.replace("lwc1 $f26, 0x48", "lwc1 $f26, 0x4c"), b) for k, a, b in r[5:6]] + r[:5] + r[6:],
]


def args(rng):
    src = common.mutate(rng, SOURCE, EDITS, rounds=(0, 0, 0, 1, 1, 2))
    if rng.random() < .02:
        src = src.replace("}", "", 1)
    rows = [tuple(r) for r in ROWS]
    for _ in range(rng.choice((0, 0, 0, 1, 1, 2))):
        try:
            rows = [tuple(r) for r in rng.choice(ROW_EDITS)(rows)]
        except (IndexError, ValueError):
            pass
    return [src, "adjust" if rng.random() < .95 else "step", [list(r) for r in rows], rng.choice(HEADERS)]


FUNCTIONS = {"conditional_field_subtract.variants": args}
WRAPPERS = {"conditional_field_subtract.variants": lambda s, n, r, h: variants(s, n, r, header=h)}
