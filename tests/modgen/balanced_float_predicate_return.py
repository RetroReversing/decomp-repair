"""Generators for balanced_float_predicate_return: the module test's predicate-stage/saved-return source and its measured rows,
mutated (limits, offsets, callees, escapes) and with edited rows (dropped, other registers, constants, shuffled stages)."""
from decomprepair.balanced_float_predicate_return import variants

from . import common

C = common.test_constants("balanced_float_predicate_return")
SOURCE = C["SOURCE"]
ROWS = [
    (' ', 'lui $at, 0x3951', 'lui $at, 0x3951'), (' ', 'ori $at, $at, 0xb717', 'ori $at, $at, 0xb717'), (' ', 'mtc1 $at, $f0', 'mtc1 $at, $f0'),
    (' ', 'nop', 'nop'), (' ', 'c.le.s $f26, $f0', 'c.le.s $f26, $f0'), (' ', 'nop', 'nop'), (' ', 'nop', 'nop'), (' ', 'bc1t .Lfirst', 'bc1t .Lfirst'),
    (' ', 'addiu $v1, $zero, 1', 'addiu $v1, $zero, 1'), (' ', 'move $v1, $zero', 'move $v1, $zero'), (' ', 'lui $at, 0xb951', 'lui $at, 0xb951'),
    (' ', 'ori $at, $at, 0xb717', 'ori $at, $at, 0xb717'), (' ', 'mtc1 $at, $f0', 'mtc1 $at, $f0'), (' ', 'nop', 'nop'),
    (' ', 'c.le.s $f0, $f26', 'c.le.s $f0, $f26'), ('o', 'addiu $v0, $zero, 1', 'nop'), (' ', 'nop', 'nop'), (' ', 'bc1t .Lsecond', 'bc1t .Lsecond'),
    ('o', '', 'addiu $v0, $zero, 1'), ('o', '', 'move $v0, $zero'), ('r', 'xori $v1, $v1, 1', 'xori $v0, $v0, 1'), ('o', 'move $v0, $zero', ''),
    ('r', 'xori $v0, $v0, 1', 'xori $v1, $v1, 1'), ('r', 'or $v0, $v1, $v0', 'or $v0, $v0, $v1'), (' ', 'jal next_value', 'jal next_value'), (' ', 'nop', 'nop'),
    ('r', 'lwc1 $f2, 0x40($s2)', 'lwc1 $f4, 0x40($s2)'), ('<', 'mov.s $f26, $f0', ''), ('r', 'add.s $f2, $f2, $f26', 'add.s $f4, $f4, $f0'),
    ('r', 'mtc1 $zero, $f0', 'mtc1 $zero, $f2'), (' ', 'nop', 'nop'), ('r', 'c.eq.s $f26, $f0', 'c.eq.s $f0, $f2'), (' ', 'nop', 'nop'), (' ', 'nop', 'nop'),
    (' ', 'bc1f .Lexit', 'bc1f .Lexit'), ('r', 'swc1 $f2, 0x40($s2)', 'swc1 $f4, 0x40($s2)'),
]
EDITS = [
    ("0x40", "0x44"), ("0.0002f", "0.0003f"), ("notify();", "notify(axis);"), ("next_value(input)", "next_value(angle_result)"), ("record_event();", "record_event(&axis);"),
    ("float axis;", "f32 axis;"), ("f32 angle_result;", "float angle_result;"), ("int upper;", "s32 upper;"), ("int lower;", "int upper2;"), ("(lower ^ 1) | (upper ^ 1)", "(upper ^ 1) | (lower ^ 1)"),
    ("!= 0)", "== 0)"), ("lower = 0;", "lower = (unsigned int) 0;"), ("upper = 0;", "upper = 0; x = 1;"), ("next_value", "other_value"), ("== 0.0f", "== 0.5f"), ("(f32) (", "(f32)("),
    ("    if (angle_result", "    angle_result = 1.0f;\n    if (angle_result"), ("    upper = 1;", "    int upper2;\n    upper = 1;"), ("    lower = 1;", "  lower = 1;"),
    ("adjust", "step"), ("{\n", "{\n    int q;\n"), ("axis = input;", "axis = input; axis = axis;"), ("(-0.0002f)", "(-0.0003f)"), ("float axis;", "volatile float axis;"), ("axis <= 0.0002f", "axis <= 0.0002F"),
    ("    int lower;", "    int lower, upper;"), ("    float axis;\n", "    float axis;\n    f32 spare;\n"), ("(upper ^ 1)", "(upper  ^ 1)"),
]
HEADERS = ["", "", "", "", "typedef volatile f32 g;", "typedef volatile float f32;", "#define axis 1", "#define upper 2", "volatile int lower;", "extern f32 angle_result;"]
ROW_EDITS = [
    lambda r: r[:24], lambda r: r[24:], lambda r: r[:-1], lambda r: [(k, a.replace("0x40", "0x44"), b.replace("0x40", "0x44")) for k, a, b in r],
    lambda r: [(k, a.replace("0x3951", "0x3952"), b.replace("0x3951", "0x3952")) for k, a, b in r], lambda r: [(k, a.replace("0xb951", "0xb952"), b.replace("0xb951", "0xb952")) for k, a, b in r],
    lambda r: [(k, a.replace("$f26", "$f24"), b) for k, a, b in r[:15]] + r[15:], lambda r: [(k, a.replace("mov.s $f26", "mov.s $f24"), b) for k, a, b in r],
    lambda r: [(k, a.replace("next_value", "other"), b.replace("next_value", "other")) for k, a, b in r], lambda r: [(" " if i == 27 else k, a, b) for i, (k, a, b) in enumerate(r)],
    lambda r: r[:7] + [(" ", "bc1f .Lfirst", "bc1f .Lfirst")] + r[8:], lambda r: r[:16] + r[17:], lambda r: [(k, a, b) for k, a, b in r if a != "nop" or b != "nop"],
    lambda r: r[:19] + r[20:], lambda r: [(k, a, b.replace("add.s $f4, $f4, $f0", "add.s $f4, $f6, $f0")) for k, a, b in r],
    lambda r: [(k, a.replace("c.eq.s $f26", "c.eq.s $f24"), b) for k, a, b in r], lambda r: [(k, a.replace("swc1 $f2", "swc1 $f6"), b) for k, a, b in r],
    lambda r: [(k, a, b) if i != 15 else (k, a, "addiu $v0, $zero, 1") for i, (k, a, b) in enumerate(r)], lambda r: [(" ", "nop", "nop")] + r,
    lambda r: [(k, a.replace("c.le.s $f0, $f26", "c.le.s $f0, $f24"), b) for k, a, b in r],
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


FUNCTIONS = {"balanced_float_predicate_return.variants": args}
WRAPPERS = {"balanced_float_predicate_return.variants": lambda s, n, r, h: variants(s, n, r, header=h)}
