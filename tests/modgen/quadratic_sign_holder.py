"""Generators for quadratic_sign_holder: the module tests' sources (a signed quadratic with a dead carrier, a sampled value copied into a saved
holder for two later calls, and the two-arm square) with their measured rows, mutated (selectors, scales, registers, scopes, macros, extra sites) and
with edited rows."""
from decomprepair import quadratic_sign_holder as qsh

from . import common

C = common.test_constants("quadratic_sign_holder")
SOURCE = C["SOURCE"]
A = common.test_constants("quadratic_arm_squares")
ARM_SOURCE = A["SOURCE"]

DEMAND = [
    'addiu $a1, $zero, 4', 'jal sample', 'addiu $a2, $zero, 5',
    'mov.s $f26, $f0', 'mul.s $f2, $f26, $f26', 'mov.s $f24, $f26', 'mtc1 $zero, $f0',
    'lui $at, 0x4020', 'ori $at, $at, 0', 'mtc1 $at, $f6', 'c.lt.s $f24, $f0',
    'nop', 'nop', 'bc1f .Lkeep', 'mul.s $f26, $f2, $f6', 'neg.s $f26, $f26', 'nop',
]
DONOR = [
    'addiu $a1, $zero, 2', 'jal sample', 'addiu $a2, $zero, 3',
    'lui $at, 0x3f00', 'ori $at, $at, 0', 'mtc1 $at, $f6', 'nop',
    'mul.s $f24, $f0, $f6', 'nop', 'nop', 'nop', 'nop', 'nop', 'nop', 'nop', 'nop', 'nop',
]
ROWS = [(' ' if '$f24' not in op else 'r', op, op.replace('$f24', '$f2')) for op in DEMAND]
ROWS += [(' ', op, op) for op in DONOR]

ARG_SOURCE = '''float sample(int port, int x, int y);
void track(int port, int mode)
{
    float axis;
    float scratch;
    float held;
    held = sample(port, 2, 3) * 0.5f;
    axis = sample(port, 6, 7);
    scratch = axis;
    axis = axis * 2.5f;
    use1(scratch);
    use2(1, scratch);
}
'''
SAMPLE_BLOCK = [
    (' ', 'addiu $a1, $zero, 6', 'addiu $a1, $zero, 6'), (' ', 'jal sample', 'jal sample'), (' ', 'addiu $a2, $zero, 7', 'addiu $a2, $zero, 7'),
    (' ', 'mov.s $f26, $f0', 'mov.s $f26, $f0'), ('r', 'mov.s $f24, $f26', 'mov.s $f22, $f26'),
] + [(' ', 'nop', 'nop')] * 8 + [
    (' ', 'jal use1', 'jal use1'), ('r', 'mov.s $f12, $f24', 'mov.s $f12, $f22'), ('r', 'mfc1 $a1, $f24', 'mfc1 $a1, $f22'), (' ', 'jal use2', 'jal use2'),
    (' ', 'nop', 'nop'), ('r', 'mfc1 $a1, $f24', 'mfc1 $a1, $f22'), (' ', 'jal use2', 'jal use2'), (' ', 'nop', 'nop'),
] + [(' ', 'nop', 'nop')] * 16
DONOR_ROWS = [(' ', op, op) for op in DONOR]
ARG_ROWS = DONOR_ROWS + SAMPLE_BLOCK

_start, _end = SOURCE.index('        axis = sample(port, 4, 5);'), SOURCE.index('        record(axis);')
TWO_SOURCE = SOURCE[:_end] + SOURCE[_start:_end] + SOURCE[_end:]

EDITS = [
    ("port, 4, 5", "port, 0, 1"), ("port, 2, 3", "port, 0, 1"), ("0.5f", "0.25f"), ("2.5f", "2.25f"), ("record(axis);", "record(axis, held);"), ("record(axis);", "record(axis, scratch);"),
    ("    if (mode)", "    preserve(&held);\n    if (mode)"), ("float held;", "volatile float held;"), ("float held;", "int held;"), ("float scratch;", "double scratch;"), ("< 0.0f", "< 1.0f"),
    ("axis = -axis;", "axis = axis;"), ("scratch = axis;", "scratch = axis + 1;"), ("sample(port, 4", "other(port, 4"), ("axis = (axis * axis) * 2.5f;", "axis = axis * axis;"),
    ("axis = (axis * axis) * 2.5f;", "axis = (axis * (axis)) * 2.5f;"), ("scratch < 0.0f", "axis < 0.0f"), ("float axis;", "float axis, other;"), ("void track", "typedef double f32;\nvoid track"),
    ("void track", "#define scratch s\nvoid track"), ("{\n        axis", "{\n        held = 1.0f;\n        axis"), ("held = sample", "held = other"), ("held = sample(port, 2, 3) * 0.5f", "held = sample(port, 2, 3)"),
    ("scratch = axis;", "scratch = axis;\n        held = 2.0f;"), ("record(held);", "record(scratch);"), ("(axis * axis)", "axis * axis"),
]
ARG_EDITS = [
    ("port, 6, 7", "port, 8, 9"), ("port, 2, 3", "port, 0, 1"), ("0.5f", "0.25f"), ("use1(scratch)", "use1(held)"), ("use2(1, scratch)", "use2(scratch, 1)"), ("use2(1, scratch)", "use2(1, scratch + 1)"),
    ("use2(1, scratch);", "use2(1, scratch);\n    use3(scratch);"), ("use1(scratch);", "use1(scratch);\n    held = 3.0f;"), ("use1(scratch);", "use1(scratch);\n    held2 = held;"), ("float held;", "volatile float held;"),
    ("scratch = axis;", "scratch = axis;\n    label: use0();"), ("scratch = axis;", "scratch = axis;\n    goto end;"), ("scratch = axis;", "scratch = axis;\n    switch (mode) { case 1: break; }"),
    ("use1(scratch)", "use1( scratch )"), ("axis * 2.5f", "axis * 2.5"), ("axis = axis * 2.5f;", "axis = axis * axis;"), ("float scratch;", "float scratch;\n    scratch = 0.0f;"),
    ("void track", "#define use2 u\nvoid track"), ("void track", "#define held h\nvoid track"), ("    scratch = axis;", "    {\n    scratch = axis;"), ("use1(scratch);", "use1(scratch); use1(scratch);"),
    ("use2(1, scratch);", "use2(1, scratch); use2(2, scratch); use2(3, scratch);"), ("use2(1, scratch);", ""), ("float held;", "float held; float use1;"),
]
HEADERS = ["", "", "", "", "#define held h", "typedef volatile f32 x;", "#define record r", "#define axis a"]

ROW_EDITS = [
    lambda r: r[:17], lambda r: r[17:], lambda r: r[1:], lambda r: r[:-1], lambda r: r + r, lambda r: r[:17] + r,
    lambda r: [(k, a.replace("0x4020", "0x4000"), b.replace("0x4020", "0x4000")) for k, a, b in r],
    lambda r: [(k, a.replace("$a1, $zero, 4", "$a1, $zero, 5"), b.replace("$a1, $zero, 4", "$a1, $zero, 5")) for k, a, b in r],
    lambda r: [(k, a.replace("$a2, $zero, 3", "move $a2, $zero"), b.replace("$a2, $zero, 3", "move $a2, $zero")) for k, a, b in r],
    lambda r: [(k, a.replace("$a1, $zero, 2", "move $a1, $zero"), b.replace("$a1, $zero, 2", "move $a1, $zero")) for k, a, b in r],
    lambda r: [(k, a.replace("0x3f00", "0x3e80"), b.replace("0x3f00", "0x3e80")) for k, a, b in r],
    lambda r: [(k, a.replace("$f24", "$f20"), b) for k, a, b in r], lambda r: [(k, a, b.replace("$f2,", "$f4,")) for k, a, b in r],
    lambda r: [(k, a.replace("bc1f", "bc1t"), b) for k, a, b in r], lambda r: [(k, a.replace("neg.s", "abs.s"), b) for k, a, b in r],
    lambda r: [(k, a, b) for k, a, b in r if a != "nop"], lambda r: [(" ", a, a) for _, a, _ in r], lambda r: [(k, a.replace("jal sample", "jal other"), b) for k, a, b in r],
    lambda r: [(k, a.replace("mul.s $f24, $f0, $f6", "mul.s $f24, $f0, $f8"), b) for k, a, b in r], lambda r: [(k, a.replace("0x3f00", "0xzz"), b) for k, a, b in r],
    lambda r: [(k, a.replace("$a1, $zero, 4", "$a1, $zero, 0x"), b) for k, a, b in r],
    lambda r: [(k, a.replace("jal use1", "jal use9"), b) for k, a, b in r], lambda r: [(k, a.replace("mfc1 $a1, $f24", "mfc1 $a2, $f24"), b) for k, a, b in r],
    lambda r: [(k, a, b.replace("$f22", "$f24")) for k, a, b in r], lambda r: [(k, a, b.replace("$f12, $f22", "$f12, $f20")) for k, a, b in r],
    lambda r: [(k, a.replace("mov.s $f24, $f26", "mov.s $f24, $f20"), b) for k, a, b in r], lambda r: [(k, a.replace("mov.s $f26, $f0", "mov.s $f26, $f2"), b.replace("mov.s $f26, $f0", "mov.s $f26, $f2")) for k, a, b in r],
]


def _args(rng, seeds, edits, rowsets, row_edits):
    src = common.mutate(rng, rng.choice(seeds), edits, rounds=(0, 0, 0, 0, 0, 1, 1, 2))
    if rng.random() < .02:
        src = src.replace("}", "", 1)
    rows = [tuple(r) for r in rng.choice(rowsets)]
    for _ in range(rng.choice((0, 0, 0, 0, 0, 1, 1))):
        try:
            rows = [tuple(r) for r in rng.choice(row_edits)(rows)]
        except (IndexError, ValueError):
            pass
    return [src, "track" if rng.random() < .95 else "g", [list(r) for r in rows], rng.choice(HEADERS)]


def args(rng):
    if rng.random() < .5:
        return _args(rng, [SOURCE, SOURCE, TWO_SOURCE], EDITS, [ROWS, ROWS, ROWS + ROWS, ROWS[:17] + ROWS], ROW_EDITS)
    return _args(rng, [ARG_SOURCE], ARG_EDITS, [ARG_ROWS], ROW_EDITS)


# ---- arm_variants
OPS = [
    'c.lt.s $f0, $f26', 'nop', 'nop', 'bc1f .Lnegative', 'mul.s $f0, $f26, $f26',
    'lui $at, 0x3e80', 'ori $at, $at, 0', 'mtc1 $at, $f2', 'nop', 'mul.s $f0, $f0, $f2',
    'lui $at, 0x3f00', 'ori $at, $at, 0', 'mtc1 $at, $f2', 'nop', 'j .Ljoin', 'add.s $f26, $f0, $f2',
    'lui $at, 0xbe00', 'ori $at, $at, 0', 'mtc1 $at, $f2', 'nop', 'mul.s $f0, $f0, $f2',
    'lui $at, 0x3f00', 'ori $at, $at, 0', 'mtc1 $at, $f2', 'nop', 'sub.s $f26, $f0, $f2',
]
SWAPS = {4: 'mul.s $f2, $f26, $f26', 7: 'mtc1 $at, $f0', 9: 'mul.s $f0, $f2, $f0', 18: 'mtc1 $at, $f0', 20: 'mul.s $f0, $f2, $f0'}
ARM_ROWS = [('r' if i in SWAPS else ' ', op, SWAPS.get(i, op)) for i, op in enumerate(OPS)]
_astart, _aend = ARM_SOURCE.index('    squared ='), ARM_SOURCE.index('    transmit(axis);')
_second = ARM_SOURCE[_astart:_aend].replace('squared', 'other').replace('0.25f', '0.75f')
ARM_TWO = (ARM_SOURCE[:_aend] + _second + ARM_SOURCE[_aend:]).replace('float squared;', 'float squared;\n    float other;')
ARM_DIFF = [(t, a.replace('0x3e80', '0x3f40'), b.replace('0x3e80', '0x3f40')) for t, a, b in ARM_ROWS]
ARM_EDITS = [
    (" * 0.25f)", " * 0.75f)"), ("0.5f;", "0.25f;"), ("(-0.125f)", "(-0.25f)"), ("transmit(axis)", "transmit(axis, squared)"), ("float axis;", "volatile float axis;"), ("float axis;", "int axis;"),
    ("float squared;", "double squared;"), ("axis * axis;", "axis * axis + 1;"), ("axis > 0.0f", "axis < 0.0f"), ("axis > 0.0f", "axis > 1.0f"), ("} else {", "} else if (input) {"),
    ("squared =\n", "squared =\n"), ("axis = input;", "axis = input; use(&squared);"), ("squared = axis * axis;", "squared = input * input;"), ("{\n    float axis;", "{\n    float axis; float spare;"),
    ("void respond", "#define squared s\nvoid respond"), ("void respond", "typedef double f32;\nvoid respond"), ("- 0.5f;", "- 0.25f;"), ("axis = input;", "squared = 0.0f;\n    axis = input;"),
    ("squared = axis * axis;", "squared =\n        axis * axis;"), ("(squared * 0.25f)", "(0.25f * squared)"), ("axis > 0.0f", "axis>0.0f"),
]
ARM_ROW_EDITS = [
    lambda r: r[:-4], lambda r: r[1:], lambda r: r + ARM_DIFF, lambda r: [(k, a.replace("0x3e80", "0x3e00"), b.replace("0x3e80", "0x3e00")) for k, a, b in r],
    lambda r: [(k, a.replace("$f26", "$f24"), b.replace("$f26", "$f24")) for k, a, b in r], lambda r: [(k, a, b.replace("mul.s $f2, $f26, $f26", "mul.s $f0, $f26, $f26")) for k, a, b in r],
    lambda r: [(k, a.replace("bc1f", "bc1t"), b) for k, a, b in r], lambda r: [(k, a.replace("j .Ljoin", "nop"), b) for k, a, b in r], lambda r: [(" ", a, a) for _, a, _ in r],
    lambda r: [(k, a.replace("0xbe00", "0xbe80"), b.replace("0xbe00", "0xbe80")) for k, a, b in r], lambda r: [(k, a.replace("0x3f00", "0x3f80"), b) for k, a, b in r],
    lambda r: [(k, a.replace("0x3f00", "0x3f80", 1), b.replace("0x3f00", "0x3f80", 1)) for k, a, b in r], lambda r: [(k, a.replace("0x3f00", "0xzz"), b) for k, a, b in r],
    lambda r: [(k, a, b.replace("mtc1 $at, $f0", "mtc1 $at, $f4")) for k, a, b in r], lambda r: [(" ", "nop", "nop")] * 3 + r,
]


def arm_args(rng):
    src = common.mutate(rng, rng.choice([ARM_SOURCE, ARM_SOURCE, ARM_TWO]), ARM_EDITS, rounds=(0, 0, 0, 0, 0, 1, 1, 2))
    if rng.random() < .02:
        src = src.replace("}", "", 1)
    rows = [tuple(r) for r in rng.choice([ARM_ROWS, ARM_ROWS, ARM_ROWS + ARM_DIFF])]
    for _ in range(rng.choice((0, 0, 0, 0, 0, 1, 1))):
        try:
            rows = [tuple(r) for r in rng.choice(ARM_ROW_EDITS)(rows)]
        except (IndexError, ValueError):
            pass
    return [src, "respond" if rng.random() < .95 else "g", [list(r) for r in rows], rng.choice(HEADERS + ["#define squared m"])]


FUNCTIONS = {"quadratic_sign_holder.variants": args, "quadratic_sign_holder.arm_variants": arm_args}
WRAPPERS = {
    "quadratic_sign_holder.variants": lambda s, n, r, h: qsh.variants(s, n, r, header=h),
    "quadratic_sign_holder.arm_variants": lambda s, n, r, h: qsh.arm_variants(s, n, r, header=h),
}
