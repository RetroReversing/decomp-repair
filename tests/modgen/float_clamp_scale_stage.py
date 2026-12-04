"""Generators for float_clamp_scale_stage: the module test's plain clamp source, its reloaded-axis variant (helper accessor) and
its signed-square variant (with the saved-axis restore), each with their measured rows, mutated and with edited rows."""
from decomprepair.float_clamp_scale_stage import variants

from . import common

C = common.test_constants("float_clamp_scale_stage")
SOURCE = C["SOURCE"]
ROWS = [
    (' ', 'lui $at, 0x4200', 'lui $at, 0x4200'), (' ', 'mtc1 $at, $f6', 'mtc1 $at, $f6'), (' ', 'nop', 'nop'),
    ('r', 'mul.s $f26, $f26, $f6', 'mul.s $f0, $f22, $f6'), ('r', 'lwc1 $f0, 0x48($s1)', 'lwc1 $f4, 0x48($s1)'), ('r', 'sub.s $f2, $f26, $f0', 'sub.s $f0, $f0, $f4'),
]
TAIL = '''
    else if (result > 32.0f) {
        *((f32 *) (((char *) record) + 0x48)) = 32.0f;
    }
    axis = *((f32 *) (((char *) record) + 0x48));
    report(axis, result);
}
'''
SIGN = '''    original = axis;
    axis = axis * axis;
    if (original < 0.0f) {
        axis = -axis;
    }
'''
SIGNED_SOURCE = SOURCE.replace('f32 axis,', 'f32 original, axis,').replace('    old =', SIGN + '    old =')
SIGNED_SOURCE = SIGNED_SOURCE[:SIGNED_SOURCE.rindex('}')] + TAIL
RESTORED_SOURCE = SIGNED_SOURCE.replace(
    '    axis = *((f32 *) (((char *) record) + 0x48));',
    '    { f32 capture = axis;\n      axis = *((f32 *) (((char *) record) + 0x48));\n      total -= axis;\n      axis = capture; }\n    axis = next_sample(record);')
SIGN_PREFIX = [
    (' ', 'jal sample', 'jal sample'), (' ', 'nop', 'nop'), (' ', 'mov.s $f26, $f0', 'mov.s $f26, $f0'), ('r', 'mtc1 $zero, $f0', 'mtc1 $zero, $f2'),
    ('o', 'mov.s $f24, $f26', 'nop'), ('r', 'c.lt.s $f24, $f0', 'c.lt.s $f0, $f2'), (' ', 'nop', 'nop'), (' ', 'nop', 'nop'), (' ', 'bc1f .Lpositive', 'bc1f .Lpositive'),
    (' ', 'mul.s $f26, $f26, $f26', 'mul.s $f26, $f26, $f26'), (' ', 'neg.s $f26, $f26', 'neg.s $f26, $f26'),
]
HELPER = 'static inline f32 *field(void *base) {\n    return (f32 *) (((char *) base) + 0x48);\n}\n'
INPLACE_SOURCE = HELPER + SOURCE.replace('old = *((f32 *) (((char *) record) + 0x48))', 'old = *field(record)').replace('axis * 32.0f', 'axis * 0.12f')
INPLACE_SOURCE = INPLACE_SOURCE[:INPLACE_SOURCE.rindex('}')] + '''
    else if (result > 32.0f) {
        *field(record) = 32.0f;
    }
    axis = *field(record);
    report(axis);
}
'''
INPLACE_ROWS = [(' ', 'lui $at, 0x3df5', 'lui $at, 0x3df5'), (' ', 'ori $at, $at, 0xc28f', 'ori $at, $at, 0xc28f')] + ROWS[1:]
EDITS = [
    ("axis * 32.0f", "axis * 64.0f"), ("axis * 0.12f", "axis * 0.13f"), ("0x48", "0x50"), ("    axis =", "    use(&result);\n    axis ="), ("f32 axis, old, result;", "f32 axis, old;\n    volatile f32 result;"),
    ("result = (((axis", "old = (((axis"), ("report(axis, result);", "report(axis, original);"), ("    axis = *((", "    inspect(axis);\n    axis = *(("), ("    axis = sample();", "    escape(&result);\n    axis = sample();"),
    ("axis = *field(record);", "report(axis);\n    axis = *field(record);"), ("axis = *field(record);", "axis = *field(other);"), ("*field(record) = 32.0f;", "*field(other) = 32.0f;"),
    ("next_sample(record)", "next_sample(axis)"), ("-32.0f", "-16.0f"), ("(f32 *)", "(float *)"), ("f32 axis", "float axis"), ("if (result <", "if (result  <"),
    ("0.0f", "0.5f"), ("original <", "axis <"), ("axis = -axis;", "axis = axis;"), ("total -= axis;", "total -= result;"), ("adjust", "step"), ("{\n", "{\n    q = 1;\n"),
    ("0.1f", "0.2f"), ("result > 32.0f", "result > 16.0f"), ("axis * axis", "axis * 2.0f"), ("axis = capture;", "axis = old;"), ("f32 capture = axis;", "f32 capture = result;"),
]
HEADERS = ["", "", "", "", "typedef volatile f32 g;", "typedef volatile float f32;", "#define axis 1", "#define result 2", "volatile f32 original;", "#define old 3"]
ROW_EDITS = [
    lambda r: r[3:], lambda r: r[:-1], lambda r: [(k, a.replace("0x48", "0x50"), b.replace("0x48", "0x50")) for k, a, b in r],
    lambda r: [(k, a.replace("0x4200", "0x4300"), b.replace("0x4200", "0x4300")) for k, a, b in r], lambda r: [(" " if "mul.s $f26" in a else k, a, b) for k, a, b in r],
    lambda r: [(k, a.replace("mul.s $f26, $f26", "mul.s $f26, $f24"), b) for k, a, b in r], lambda r: [(k, a.replace("$f6", "$f8"), b) for k, a, b in r if "mtc1" in a] + [x for x in r if "mtc1" not in x[1]],
    lambda r: [(k, a.replace("sub.s $f2, $f26", "sub.s $f2, $f24"), b) for k, a, b in r], lambda r: [(k, a, b.replace("mul.s $f0, $f22, $f6", "mul.s $f22, $f22, $f6")) for k, a, b in r],
    lambda r: [(k, a, b.replace("$f6", "$f8") if "mul.s" in b else b) for k, a, b in r], lambda r: [(k, a, b.replace("$f4", "$f8")) for k, a, b in r],
    lambda r: [(k, a.replace("c.lt.s $f24", "c.lt.s $f22"), b) for k, a, b in r], lambda r: [(k, a.replace("mov.s $f24, $f26", "mov.s $f24, $f20"), b) for k, a, b in r],
    lambda r: [(k, a, b) for k, a, b in r if "neg.s" not in a], lambda r: [(" ", a, b) if "mtc1 $zero" in a else (k, a, b) for k, a, b in r],
    lambda r: [(k, a.replace("0x4200", "0x4200"), b) for k, a, b in r][1:], lambda r: [("o", "nop", "nop")] + r,
]


def args(rng):
    kind = rng.choice(("plain", "plain", "signed", "restored", "inplace"))
    base, rows = {"plain": (SOURCE, ROWS), "signed": (SIGNED_SOURCE, SIGN_PREFIX + ROWS), "restored": (RESTORED_SOURCE, SIGN_PREFIX + ROWS),
                  "inplace": (INPLACE_SOURCE, INPLACE_ROWS)}[kind]
    src = common.mutate(rng, base, EDITS, rounds=(0, 0, 0, 1, 1, 2))
    if rng.random() < .02:
        src = src.replace("}", "", 1)
    rows = [tuple(r) for r in rows]
    for _ in range(rng.choice((0, 0, 0, 1, 1, 2))):
        try:
            rows = [tuple(r) for r in rng.choice(ROW_EDITS)(rows)]
        except (IndexError, ValueError):
            pass
    return [src, "adjust" if rng.random() < .95 else "step", [list(r) for r in rows], rng.choice(HEADERS)]


FUNCTIONS = {"float_clamp_scale_stage.variants": args}
WRAPPERS = {"float_clamp_scale_stage.variants": lambda s, n, r, h: variants(s, n, r, header=h)}
