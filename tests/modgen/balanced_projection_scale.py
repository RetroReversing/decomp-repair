"""Generators for balanced_projection_scale: the module test's projection source and measured rows (the predicate stage of
balanced_float_predicate_return plus the late scale rows), mutated and with edited rows."""
from decomprepair.balanced_projection_scale import variants

from . import balanced_float_predicate_return as predicate
from . import common

C = common.test_constants("balanced_projection_scale")
SOURCE = C["SOURCE"]
EARLY = [tuple(r) for r in predicate.ROWS[:24]]
LATE = [
    (' ', 'jal angle_cos', 'jal angle_cos'), (' ', 'add.s $f12, $f12, $f20', 'add.s $f12, $f12, $f20'), ('o', 'nop', ''),
    ('o', 'mul.s $f0, $f26, $f0', ''), (' ', 'lui $at, 0x3e80', 'lui $at, 0x3e80'), (' ', 'ori $at, $at, 0', 'ori $at, $at, 0'),
    (' ', 'mtc1 $at, $f8', 'mtc1 $at, $f8'), (' ', 'nop', 'nop'), ('r', 'mul.s $f26, $f30, $f8', 'mul.s $f2, $f30, $f8'),
    (' ', 'lwc1 $f6, 8($s1)', 'lwc1 $f6, 8($s1)'), ('o', '', 'mul.s $f0, $f26, $f0'), ('r', 'sub.s $f2, $f26, $f6', 'sub.s $f2, $f2, $f6'),
]
ROWS = EARLY + LATE
EDITS = [
    ("0.25f", "0.5f"), ("0.25f", "0.25F"), ("+ 8", "+ 12"), ("angle_cos", "other"), ("angle_sin", "angle_cos"), ("0.0002f", "0.0003f"),
    ("report(horizontal", "report(projection, horizontal"), ("record_event();", "record_event(&projection);"), ("value * 0.25f", "projection * 0.25f"),
    ("float axis;", "volatile float axis;"), ("f32 value;", "volatile f32 value;"), ("int upper;", "s32 upper;"), ("int lower;", "int upper2;"),
    ("(lower ^ 1) | (upper ^ 1)", "(upper ^ 1) | (lower ^ 1)"), ("!= 0)", "== 0)"), ("f32 prior;", "float prior;"), ("f32 result;", "f32 result;\n    f32 spare;"),
    ("projection = *", "projection = (f32) *"), ("adjust", "step"), ("{\n", "{\n    int q;\n"), ("    value = input;\n", "    value = input; value = value;\n"),
    ("* 0.05f", "* 0.5f"), ("vertical += (projection", "vertical += (value"), ("horizontal += (projection", "horizontal += (prior"), ("result;\n    report", "result;\n    use(result);\n    report"),
    ("(f32 *)", "(float *)"), ("    f32 projection;\n", "    f32 projection;\n    f32 horizontal2;\n"), ("0.0f;\n    float vertical", "0.0f;\n    float vertical"),
]
HEADERS = ["", "", "", "", "typedef volatile f32 g;", "#define value 1", "#define angle_cos c", "volatile int lower;", "#include <a.h>"]
ROW_EDITS = [
    lambda r: r[:24], lambda r: r[24:], lambda r: r[:-1], lambda r: [(k, a.replace("0x3e80", "0x3f00"), b.replace("0x3e80", "0x3f00")) for k, a, b in r],
    lambda r: [(k, a.replace("8($s1)", "12($s1)"), b.replace("8($s1)", "12($s1)")) for k, a, b in r], lambda r: [(k, a.replace("angle_cos", "other"), b.replace("angle_cos", "other")) for k, a, b in r],
    lambda r: [(k, a.replace("$f26, $f30", "$f26, $f26"), b) for k, a, b in r], lambda r: [(k, a.replace("$f2, $f26, $f6", "$f4, $f26, $f6"), b) for k, a, b in r],
    lambda r: [(k, a, b.replace("mul.s $f2, $f30", "mul.s $f4, $f30")) for k, a, b in r], lambda r: [(k, a, b) for k, a, b in r if k != 'o' or not a.startswith('mul.s $f0')],
    lambda r: [(" ", "nop", "nop")] + r, lambda r: [(k, a, b) for k, a, b in r if a != "nop"], lambda r: r[:30] + r[31:], lambda r: r[:20] + r[21:],
    lambda r: [(k, a.replace("0xb951", "0xb952"), b.replace("0xb951", "0xb952")) for k, a, b in r],
    lambda r: [(k, a.replace("c.le.s $f26, $f0", "c.le.s $f24, $f0"), b) for k, a, b in r],
    lambda r: r[24:] + r[:24], lambda r: [(k, a.replace("0x3e80", "0x7fffffff"), b.replace("0x3e80", "0x7fffffff")) for k, a, b in r],
    lambda r: [(k, a.replace("8($s1)", "0x99999999999999999999999999999999999999999($s1)"), b.replace("8($s1)", "0x99999999999999999999999999999999999999999($s1)")) for k, a, b in r],
]


def args(rng):
    src = common.mutate(rng, SOURCE, EDITS, rounds=(0, 0, 0, 1, 1, 2))
    rows = list(ROWS)
    for _ in range(rng.choice((0, 0, 0, 0, 1, 1, 2))):
        try:
            rows = [tuple(r) for r in rng.choice(ROW_EDITS)(rows)]
        except (IndexError, ValueError):
            pass
    return [src, "adjust" if rng.random() < .95 else "step", [list(r) for r in rows], rng.choice(HEADERS)]


def run(source, name, rows, header):
    return variants(source, name, [tuple(r) for r in rows], header=header)


FUNCTIONS = {"balanced_projection_scale.variants": args}
WRAPPERS = {"balanced_projection_scale.variants": run}
