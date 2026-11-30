"""Generators for trig_axis_reuse: the module test's global-carry source and its guarded-load variant, each with their measured rows,
mutated (offsets, callees, extra uses, escapes) and with edited rows (dropped, other registers/offsets)."""
from decomprepair.trig_axis_reuse import variants

from . import common

C = common.test_constants("trig_axis_reuse")
SOURCE = C["SOURCE"]
ROWS = [
    (' ', 'lwc1 $f26, 0x48($s1)', 'lwc1 $f26, 0x48($s1)'),
    (' ', 'lui $at, %hi(weight)', 'lui $at, %hi(weight)'),
    (' ', 'lwc1 $f0, %lo(weight)($at)', 'lwc1 $f0, %lo(weight)($at)'),
    (' ', 'sub.s $f0, $f0, $f26', 'sub.s $f0, $f0, $f26'),
    ('r', 'lwc1 $f26, 0x50($s1)', 'lwc1 $f22, 0x50($s1)'),
    (' ', 'jal sine', 'jal sine'),
    (' ', 'nop', 'nop'),
    ('r', 'mul.s $f0, $f26, $f0', 'mul.s $f0, $f22, $f0'),
    (' ', 'jal cosine', 'jal cosine'),
    (' ', 'nop', 'nop'),
    ('r', 'mul.s $f0, $f26, $f0', 'mul.s $f0, $f22, $f0'),
]
GUARDED_SOURCE = SOURCE.replace(
    '    carry = *((f32 *) (((char *) record) + 0x48));\n    weight -= carry;',
    '    carry = *((f32 *) (((char *) record) + 0x50));\n    ok = 1;\n    if (!(carry <= 0.025f)) {\n'
    '        *((f32 *) (((char *) record) + 0x38)) = carry;\n    }',
).replace('    f32 carry;', '    int ok;\n    f32 carry;').replace('(axis * sine(angle))', 'axis * sine(angle)')
GUARDED_ROWS = [
    (' ', 'lwc1 $f26, 0x50($s1)', 'lwc1 $f26, 0x50($s1)'),
    (' ', 'c.le.s $f26, $f2', 'c.le.s $f26, $f2'),
    (' ', 'nop', 'nop'),
    (' ', 'bc1f .Lstore', 'bc1f .Lstore'),
    (' ', 'swc1 $f26, 0x38($s1)', 'swc1 $f26, 0x38($s1)'),
] + ROWS[4:]
EDITS = [
    ("0x48", "0x54"), ("0x50", "0x54"), ("0x38", "0x3c"), ("cosine(angle)", "another(angle)"), ("report(x, z);", "report(x, z, carry);"), ("report(x, z);", "report(x, z, axis);"),
    ("report(x, z);", "report(x, z, &carry);"), ("weight", "other"), ("f32 carry;", "float carry;"), ("f32 axis;", "int axis;"), ("(axis * sine(angle))", "axis * sine(angle)"),
    ("(axis * cosine(angle))", "axis * cosine(angle)"), ("x += ", "x  += "), ("x += ", "z += "), ("    x = 0.0f;", "    x = 0.0f; carry = 1.0f;"), ("axis *", "carry *"),
    ("    report", "    axis = 1.0f; report"), ("adjust", "step"), ("{\n", "{\n    int q;\n"), ("sine(angle)", "sine(axis)"), ("f32 x;", "f32 x, y;"),
    ("    weight -= carry;", "    weight -= carry; /* c */"), ("extern f32", "extern volatile f32"), ("    z = 0.0f;\n", "    z = 0.0f;\n    if (angle) {\n"), ("0.025f", "0.5f"),
]
HEADERS = ["", "", "", "", "typedef volatile f32 g;", "typedef volatile float f32;", "#define carry 1", "#define axis 2", "volatile f32 x;", "extern f32 carry;"]
ROW_EDITS = [
    lambda r: r[4:], lambda r: r[:-1], lambda r: [(k, a, b) for k, a, b in r if "jal cosine" not in a], lambda r: [(k, a.replace("0x48", "0x4c"), b.replace("0x48", "0x4c")) for k, a, b in r[:1]] + r[1:],
    lambda r: [(k, a.replace("$f26", "$f24"), b) for k, a, b in r[:4]] + r[4:], lambda r: [(k, a, b.replace("$f22", "$f26")) for k, a, b in r],
    lambda r: [(k, a, b.replace("$f22", "$f20")) for k, a, b in r[4:5]] + r[:4] + r[5:], lambda r: [(k, a.replace("weight", "other"), b.replace("weight", "other")) for k, a, b in r],
    lambda r: [(k, a, b) for k, a, b in r if a != "nop"], lambda r: r[:3] + [(" ", "sub.s $f2, $f2, $f26", "sub.s $f2, $f2, $f26")] + r[4:],
    lambda r: [(k, a.replace("jal sine", "jal cosine"), b.replace("jal sine", "jal cosine")) for k, a, b in r],
    lambda r: [(k, a.replace("0x50", "0x54"), b.replace("0x50", "0x54")) for k, a, b in r], lambda r: [(k, a, b.replace("mul.s", "add.s")) for k, a, b in r[-1:]] and r[:-1] + [("r", r[-1][1], "mul.s $f0, $f24, $f0")],
    lambda r: [(" ", "nop", "nop")] * 2 + r, lambda r: r[:5] + [(" ", "nop", "nop")] * 3 + r[5:], lambda r: [("i", "", "nop")] + r,
    lambda r: [(k, a.replace("c.le.s", "c.lt.s"), b) for k, a, b in r], lambda r: [(k, a.replace("0x38", "0x3c"), b) for k, a, b in r],
    lambda r: [(k, a.replace("swc1 $f26", "swc1 $f24"), b) for k, a, b in r],
]


def args(rng):
    guarded = rng.random() < .4
    src = common.mutate(rng, GUARDED_SOURCE if guarded else SOURCE, EDITS, rounds=(0, 0, 0, 1, 1, 2))
    if rng.random() < .02:
        src = src.replace("}", "", 1)
    rows = [tuple(r) for r in (GUARDED_ROWS if guarded else ROWS)]
    for _ in range(rng.choice((0, 0, 0, 1, 1, 2))):
        try:
            rows = [tuple(r) for r in rng.choice(ROW_EDITS)(rows)]
        except (IndexError, ValueError):
            pass
    return [src, "adjust" if rng.random() < .95 else "step", [list(r) for r in rows], rng.choice(HEADERS)]


FUNCTIONS = {"trig_axis_reuse.variants": args}
WRAPPERS = {"trig_axis_reuse.variants": lambda s, n, r, h: variants(s, n, r, header=h)}
