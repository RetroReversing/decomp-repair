"""Generators for balanced_selector_zero: the module test's source (a signed countdown, a duplicated-arm selector, a shared square and two zero
materializations through a frame slot) with its measured countdown, square and zero rows, both mutated (offsets, helpers, types, arms, macros,
frame slot uses) and with edited rows."""
from decomprepair.balanced_selector_zero import variants

from . import common

C = common.test_constants("balanced_selector_zero")
SOURCE = C["SOURCE"]


def same(*operations):
    return [(' ', op, op) for op in operations]


COUNTDOWN = same('lb $v0, 0x14($s1)', 'beqz $v0, 0x30') + [
    ('<', 'move $v1, $v0', ''),
    ('r', 'addiu $v0, $v1, -1', 'addiu $v0, $v0, -1'),
] + same('sb $v0, 0x14($s1)', 'nop', 'nop')
SQUARE = same('bc1f .L40', 'mul.s $f2, $f26, $f26') + [('>', '', 'sll $v0, $s0, 0x10')] + same(
    'lui $at, 0x3e80', 'ori $at, $at, 0', 'mtc1 $at, $f0', 'nop',
    'j update+0x44', 'mul.s $f26, $f2, $f0',
    'lui $at, 0xbe00', 'ori $at, $at, 0', 'mtc1 $at, $f0', 'nop',
    'mul.s $f26, $f2, $f0', 'nop',
)
ZEROS = same('jal probe', 'nop', 'nop') + [
    ('|', 'mtc1 $zero, $f22', 'mov.s $f22, $f24'),
    ('o', 'nop', ''),
] + same('jal restore', *(['nop'] * 9)) + [
    ('<', 'mtc1 $zero, $f0', ''),
    ('o', 'nop', ''),
    ('r', 'c.lt.s $f0, $f30', 'c.lt.s $f24, $f30'),
] + same('nop', 'nop', 'nop')
ROWS = COUNTDOWN + SQUARE + ZEROS

EDITS = [
    ("s16 mode;", "volatile s16 mode;"), ("s16 mode;", "int mode;"), ("s16 mode;", "s16 mode, other;"), ("axis = squared * 0.25f;", "axis = squared * 0.5f;"), ("0.25f", "0.125f"), ("(-0.125f)", "(-0.25f)"),
    ("switch (mode) {", "observe(frame.spare[0]);\n    switch (mode) {"), ("switch (mode) {", "observe(&frame);\n    switch (mode) {"), ("switch (mode) {", "observe(&mode);\n    switch (mode) {"),
    ("} else {\n            fallback_value", "} else {\n            report(squared);\n            fallback_value"), ("typedef unsigned int u32;", "typedef unsigned long long u32;"),
    ("typedef signed char s8;", "typedef char s8;"), ("typedef signed short s16;", "typedef short s16;"), ("typedef signed short s16;", "typedef  signed  short  int  s16;"), ("typedef float f32;", "typedef double f32;"),
    ("typedef unsigned int u32;", "typedef unsigned u32;"), ("0x14", "0x18"), ("(old_count - 1)", "(old_count - 2)"), ("old_count != 0", "old_count == 0"), ("signed_field(", "other_field("),
    ("inline static s8", "static s8"), ("char *data, int offset", "char *data, int offs"), ("old_count = ", "old_count=  "), ("if (mode) {\n                axis", "if (mode) {\n                axis"),
    ("visit(state);\n        } else {\n            visit(state);", "visit(state);\n        } else {\n            visit(other);"), ("case 1:", "case 1: other();"), ("s8 old_count;", "s16 old_count;"),
    ("f32 saved;", "f32 saved; f32 spare;"), ("u32 spare[1];", "u32 spare[2];"), ("u32 spare[1];", "unsigned int spare[1];"), ("} frame;", "} frame, *frame2;"), ("passes = 0;", "passes = 0; frame.spare[0] = 1;"),
    ("probe(&frame.components[0]) <= 0.01f", "probe(&frame.components[0]) <= 1"), ("fallback_value = 0.0f;", "fallback_value = 1.0f;"), ("fallback_value = 0.0f;", "fallback_value = 0.0f; fallback_value = 0.0f;"),
    ("!(magnitude > 0.0f)", "!(magnitude > 1.0f)"), ("!(magnitude > 0.0f)", "!(axis > 0.0f)"), ("f32 magnitude;", "volatile f32 magnitude;"), ("repair_branch_zero", "x"),
    ("void update(", "int repair_branch_zero;\nvoid update("), ("squared = axis * axis;\n        if", "squared = axis * axis;\n        use(squared);\n        if"), ("passes = 1;", "passes = 2;"),
    ("restore(state);", "restore(state); restore(state);"), ("switch (mode)", "switch (axis)"), ("case 0:", "case 0: {"), ("axis > 0.0f", "axis < 0.0f"), ("squared = axis * axis;", "squared = axis * magnitude;"),
]
HEADERS = ["", "", "", "", "#define squared s", "#define frame f", "#pragma STDC FENV_ACCESS ON", "#define s8 char", "typedef volatile s16 g;", "#define repair_branch_zero z", "#define mode m"]
ROW_EDITS = [
    lambda r: r[7:], lambda r: r[:-4], lambda r: r[:7] + r[19:], lambda r: r[:19] + r[32:], lambda r: r[1:], lambda r: r + r, lambda r: r + [(" ", "nop", "nop")] * 20,
    lambda r: [(" ", "nop", "nop")] * 60 + r, lambda r: r[:7] + [(" ", "nop", "nop")] * 500 + r[7:],
    lambda r: [(k, a.replace("0x14", "0x18"), b.replace("0x14", "0x18")) for k, a, b in r], lambda r: [(k, a.replace("lb $v0", "lbu $v0"), b.replace("lb $v0", "lbu $v0")) for k, a, b in r],
    lambda r: [(k, a.replace("0x3e80", "0x3e00"), b.replace("0x3e80", "0x3e00")) for k, a, b in r], lambda r: [(k, a.replace("0xbe00", "0xbe80"), b.replace("0xbe00", "0xbe80")) for k, a, b in r],
    lambda r: [(k, a.replace("jal probe", "jal other"), b.replace("jal probe", "jal other")) for k, a, b in r], lambda r: [(k, a.replace("jal restore", "jal other"), b.replace("jal restore", "jal other")) for k, a, b in r],
    lambda r: [(k, a.replace("$f22", "$f0"), b.replace("$f22", "$f0").replace("$f24", "$f0")) for k, a, b in r], lambda r: [(k, a, b.replace("c.lt.s $f24", "c.lt.s $f26")) for k, a, b in r],
    lambda r: [(k, a.replace("sll $v0, $s0, 0x10", "nop"), b.replace("sll $v0, $s0, 0x10", "nop")) for k, a, b in r],
    lambda r: [(k, a.replace("bc1f .L40", "bc1t .L40"), b.replace("bc1f .L40", "bc1t .L40")) for k, a, b in r], lambda r: [(k, a.replace("j update+0x44", "nop"), b) for k, a, b in r],
    lambda r: [(k, a.replace("beqz $v0, 0x30", "bnez $v0, 0x30"), b) for k, a, b in r], lambda r: [(k, a, b.replace("addiu $v0, $v0, -1", "addiu $v0, $v0, -2")) for k, a, b in r],
    lambda r: [(k, a.replace("sb $v0", "sh $v0"), b.replace("sb $v0", "sh $v0")) for k, a, b in r], lambda r: [(k, a.replace("0x3e80", "0xzz"), b) for k, a, b in r],
    lambda r: [(k, a.replace("0x14($s1)", "0x1x($s1)"), b) for k, a, b in r], lambda r: [(k, a.replace("mtc1 $zero, $f0", "mtc1 $zero, $f2"), b) for k, a, b in r],
    lambda r: [(k, a, b) for k, a, b in r if a != "nop"], lambda r: [(" ", a, a) for _, a, _ in r],
]


def args(rng):
    src = common.mutate(rng, SOURCE, EDITS, rounds=(0, 0, 0, 0, 0, 0, 1, 1, 2))
    if rng.random() < .02:
        src = src.replace("}", "", 1)
    rows = [tuple(r) for r in ROWS]
    for _ in range(rng.choice((0, 0, 0, 0, 0, 0, 1, 1))):
        try:
            rows = [tuple(r) for r in rng.choice(ROW_EDITS)(rows)]
        except (IndexError, ValueError):
            pass
    return [src, "update" if rng.random() < .95 else "g", [list(r) for r in rows], rng.choice(HEADERS), rng.choice([65536] * 6 + [100, 500, 1000, 1500, 2000, 3000])]


FUNCTIONS = {"balanced_selector_zero.variants": args}
WRAPPERS = {"balanced_selector_zero.variants": lambda s, n, r, h, m: variants(s, n, r, header=h, max_bytes=m)}
