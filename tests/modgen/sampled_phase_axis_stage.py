"""Generators for sampled_phase_axis_stage: the module test's in-place sources and rows (variants) and the staged sources
with guard rows (staged_variants), mutated in source and in rows."""
from decomprepair.sampled_phase_axis_stage import staged_variants, variants

from . import common

C = common.test_constants("sampled_phase_axis_stage")
SOURCE, STAGED_SOURCE = C["SOURCE"], C["STAGED_SOURCE"]
ROWS = [
    ('r', 'lwc1 $f22, 0x50($s1)', 'lwc1 $f2, 0x50($s1)'), ('r', 'c.le.s $f22, $f2', 'c.le.s $f2, $f4'),
    ('r', 'swc1 $f22, 0x34($s1)', 'swc1 $f2, 0x34($s1)'), (' ', 'addiu $a1, $zero, 4', 'addiu $a1, $zero, 4'),
    (' ', 'jal sample', 'jal sample'), (' ', 'addiu $a2, $zero, 5', 'addiu $a2, $zero, 5'),
    ('r', 'neg.s $f26, $f0', 'neg.s $f22, $f0'), (' ', 'lui $at, 0x4200', 'lui $at, 0x4200'),
    (' ', 'mtc1 $at, $f6', 'mtc1 $at, $f6'), (' ', 'nop', 'nop'),
    ('r', 'mul.s $f26, $f26, $f6', 'mul.s $f2, $f22, $f6'), (' ', 'lwc1 $f0, 0x48($s1)', 'lwc1 $f0, 0x48($s1)'),
    ('r', 'sub.s $f2, $f26, $f0', 'sub.s $f2, $f2, $f0'),
]
GUARD = ['lwc1 $f26, 0x14($s0)', 'lui $at, 0x3e80', 'ori $at, $at, 0', 'mtc1 $at, $f2', 'nop', 'c.le.s $f26, $f2']
GUARDS = [('r' if '$f26' in op else ' ', op, op.replace('$f26', '$f20')) for op in GUARD]
GUARDS += [(' ', op, op) for op in GUARD]
STAGED = [(' ', op, op) for op in ['addiu $a1, $zero, 4', 'jal sample', 'addiu $a2, $zero, 5', 'lui $at, 0x3e80', 'ori $at, $at, 0']] + [
    ('r', 'mtc1 $at, $f22', 'mtc1 $at, $f26'), ('r', 'neg.s $f26, $f0', 'neg.s $f22, $f0'), ('r', 'c.le.s $f26, $f22', 'c.le.s $f22, $f26'),
] + [(' ', op, op) for op in ['lui $at, 0x4080', 'mtc1 $at, $f6', 'nop']] + [
    ('r', 'mul.s $f26, $f26, $f6', 'mul.s $f22, $f22, $f6'), (' ', 'lwc1 $f0, 0x18($s0)', 'lwc1 $f0, 0x18($s0)'),
    ('r', 'sub.s $f2, $f26, $f0', 'sub.s $f2, $f22, $f0'),
]
EDITS = [
    ("32.0f", "64.0f"), ("input, 4, 5", "input, 6, 7"), ("0x50", "0x54"), ("0x48", "0x4c"), ("report(result);", "report(result, carry);"),
    ("report(result);", "report(result, axis);"), ("axis = -sample", "if (input) goto scale_here;\n    axis = -sample"), ("0.0002f", "0.0003f"),
    ("f32 carry;", "float carry;"), ("quiet = 1;", "quiet = 1; /* c */"), ("0.1f", "0.2f"), ("(f32 *)", "(float *)"), ("    f32 old;", "    volatile f32 old;"),
    ("axis * 32.0f", "axis * 32.0"), ("carry = *", "carry = 0; carry = *"), ("input, 2, 3", "input, 2, 4"), ("axis = sample(input, 2, 3)", "axis = other(input, 2, 3)"),
    ("result = axis", "#define X 1\n    result = axis"), ("sample", "carry"), ("scale_here:", "scale_here: result = 0;"),
    ("axis *= 4.0f;", "axis *= 8.0f;"), ("observe(next, guard);\n}", "observe(next, holder);\n}"), ("observe(next, guard);\n}", "observe(next, axis);\n}"),
    ("0.25f", "0.5f"), ("0x14", "0x1c"), ("0x18", "0x1c"), ("axis == 0.0f", "axis <= 0.0f"), ("holder", "first"), ("port, 4, 5", "port, 4, 6"),
    ("f32 axis;", "f32 axis, extra;"), ("f32 first;", "f32 first;\n    int g;"), ("axis *= 4.0f;", "axis *= 4.0f; /* x */"), ("    f32 first;", "    volatile f32 first;"),
]
HEADERS = ["", "", "", "typedef float f32;", "typedef volatile f32 g;", "typedef double f32;", "typedef volatile float f32;", "#define carry 1", "#define holder 1",
           "#define old 3", "#define sample 3"]
ROW_EDITS = [
    lambda r: r[3:], lambda r: r[:7], lambda r: r[:-1], lambda r: r[1:], lambda r: r[:-2],
    lambda r: [(k, a.replace("0x50", "0x54"), b.replace("0x50", "0x54")) for k, a, b in r],
    lambda r: [(k, a.replace("0x4200", "0x4300"), b.replace("0x4200", "0x4300")) for k, a, b in r],
    lambda r: [(k, a.replace("0x18", "0x1c"), b.replace("0x18", "0x1c")) for k, a, b in r],
    lambda r: [(k, a.replace("0x4080", "0x4000"), b) for k, a, b in r],
    lambda r: [(k, a.replace("$a1, $zero, 4", "$a1, $zero, 6"), b) for k, a, b in r],
    lambda r: [(k, a.replace("c.le.s $f22, $f2", "c.le.s $f22, $f4"), b) for k, a, b in r],
    lambda r: [(k, a, b.replace("$f22", "$f20")) for k, a, b in r],
    lambda r: [(k, a, b.replace("$f26", "$f22")) for k, a, b in r],
    lambda r: [(k, a.replace("$f26", "$f24"), b) for k, a, b in r],
    lambda r: [(k, a, b) for k, a, b in r if "nop" not in a],
    lambda r: [("o", "nop", "nop")] + r, lambda r: [(" ", a, a) if k == "r" else (k, a, b) for k, a, b in r],
    lambda r: [(k, "move $a1, $zero" if "$a1" in a else a, b) for k, a, b in r],
    lambda r: [(k, a, b) if "mul.s" not in a else (k, a, "mul.s $f2, $f2, $f6") for k, a, b in r],
    lambda r: [(k, a.replace("mul.s $f26, $f26", "mul.s $f22, $f26"), b) for k, a, b in r],
    lambda r: [(k, a.replace("ori $at, $at, 0", "ori $at, $at, 1"), b) for k, a, b in r],
    lambda r: [(k, a, b) for k, a, b in r if "ori" not in a],
    lambda r: [(k, a, b) for k, a, b in r[:-1]] + [r[-1][:1] + ("sub.s $f2, $f24, $f0", r[-1][2])],
]


def _rows(rng, rows):
    rows = [tuple(r) for r in rows]
    for _ in range(rng.choice((0, 0, 0, 1, 1, 2))):
        try:
            rows = [tuple(r) for r in rng.choice(ROW_EDITS)(rows)]
        except (IndexError, ValueError):
            pass
    return [list(r) for r in rows]


def args(rng):
    src = common.mutate(rng, SOURCE, EDITS, rounds=(0, 0, 0, 1, 1, 2))
    if rng.random() < .02:
        src = src.replace("}", "", 1)
    return [src, "adjust" if rng.random() < .95 else "step", _rows(rng, ROWS), rng.choice(HEADERS)]


def staged_args(rng):
    src = common.mutate(rng, STAGED_SOURCE, EDITS, rounds=(0, 0, 0, 1, 1, 2))
    if rng.random() < .02:
        src = src.replace("}", "", 1)
    rows = GUARDS + STAGED if rng.random() < .85 else GUARDS[:6] + STAGED
    return [src, "update" if rng.random() < .95 else "step", _rows(rng, rows), rng.choice(HEADERS)]


FUNCTIONS = {"sampled_phase_axis_stage.variants": args, "sampled_phase_axis_stage.staged_variants": staged_args}
WRAPPERS = {"sampled_phase_axis_stage.variants": lambda s, n, r, h: variants(s, n, r, header=h),
            "sampled_phase_axis_stage.staged_variants": lambda s, n, r, h: staged_variants(s, n, r, header=h)}
