"""Generators for scaled_blend_input: the module test's source (an integer conversion and a sampled call blended into saved locals) with its
measured donor, factor, cast and sample rows, both mutated (offsets, callees, types, scopes, macros) and with edited rows."""
from decomprepair.scaled_blend_input import variants

from . import common

C = common.test_constants("scaled_blend_input")
SOURCE = C["SOURCE"]


def rows_(ops):
    return [(' ', op, op) for op in ops]


DONOR = rows_(['lwc1 $f26, 0x20($s0)', 'lui $at, %hi(phase)', 'lwc1 $f0, %lo(phase)($at)', 'sub.s $f0, $f0, $f26'])
FACTOR = rows_(['lui $at, 0x3e80', 'ori $at, $at, 0', 'mtc1 $at, $f4'])
TAIL = rows_(['mul.s $f0, $f0, $f4', 'add.s $f0, $f0, $f2'])
CAST = FACTOR + [
    ('r', 'mtc1 $s0, $f26', 'mtc1 $s0, $f0'), (' ', 'nop', 'nop'), ('r', 'cvt.s.w $f26, $f26', 'cvt.s.w $f0, $f0'),
    ('r', 'mul.s $f26, $f26, $f4', 'mul.s $f0, $f0, $f4'), (' ', 'lwc1 $f2, 0x14($s0)', 'lwc1 $f2, 0x14($s0)'),
    ('r', 'sub.s $f0, $f26, $f2', 'sub.s $f0, $f0, $f2'),
] + TAIL
SAMPLE = rows_(['jal sample', 'addiu $a2, $zero, 3']) + FACTOR + [
    (' ', 'nop', 'nop'), ('r', 'mul.s $f26, $f0, $f4', 'mul.s $f0, $f0, $f4'), (' ', 'lwc1 $f2, 0x18($s0)', 'lwc1 $f2, 0x18($s0)'),
    ('r', 'sub.s $f0, $f26, $f2', 'sub.s $f0, $f0, $f2'),
] + TAIL
ROWS = DONOR + CAST + SAMPLE

EDITS = [
    ("0x20", "0x24"), ("0x14", "0x1c"), ("0x18", "0x1c"), ("0.25f", "0.5f"), ("0.25f", "0.25F"), ("0.25f", "1e"), ("sampled = sample(", "sampled = other("),
    ("s32 step;", "volatile s32 step;"), ("s32 step;", "int step;"), ("s32 step;", "s8 step;"), ("s32 step;", "u32 step;"), ("f32 holder;", "float holder;"),
    ("f32 holder;", "int holder;"), ("f32 sampled;", "float sampled;"), ("report(next_x, next_y);", "report(holder);"), ("report(next_x, next_y);", "report(&next_x);"),
    ("    step = input;", "    send(&holder);\n    step = input;"), ("    step = input;", "    holder = 1.0f;\n    step = input;"), ("phase -= holder;", "phase -= holder; // c"),
    ("(f32) step", "(float) step"), ("(f32) step", "(s32) step"), ("(f32) step", "step"), ("void update", "typedef double f32;\nvoid update"),
    ("void update", "typedef  float  f32;\nvoid update"), ("void update", "#define step s\nvoid update"), ("void update", "#define s32 int\nvoid update"),
    ("void update", "#define holder h\nvoid update"), ("    sampled = ", "    sampled=" ), ("current_y;", "current_y; f32 spare;"), ("char *record", "char *record, int q"),
    ("holder = *", "holder=*"), ("    step = input;", "    if (input) {\n    step = input;\n    }"), ("next_y = ", "next_y= "),
]
HEADERS = ["", "", "", "", "#define holder h", "typedef volatile f32 x;", "#define sampled s", "#define f32 float"]
ROW_EDITS = [
    lambda r: r[4:], lambda r: r[:-1], lambda r: r[:-6], lambda r: r + r, lambda r: r[:4] + r[5:], lambda r: [(" ", "nop", "nop")] * 9 + r,
    lambda r: [(k, a.replace("0x14", "0x1c"), b.replace("0x14", "0x1c")) for k, a, b in r], lambda r: [(k, a.replace("0x18", "0x1c"), b) for k, a, b in r],
    lambda r: [(k, a.replace("0x20($s0)", "0x24($s0)"), b.replace("0x20($s0)", "0x24($s0)")) for k, a, b in r],
    lambda r: [(k, a.replace("$f26", "$f24"), b) for k, a, b in r], lambda r: [(k, a.replace("jal sample", "jal other"), b.replace("jal sample", "jal other")) for k, a, b in r],
    lambda r: [(k, a, b.replace("mul.s $f0, $f0, $f4", "mul.s $f2, $f0, $f4")) for k, a, b in r], lambda r: [(k, a.replace("0x3e80", "0x3e00"), b.replace("0x3e80", "0x3e00")) for k, a, b in r],
    lambda r: [(k, a.replace("phase", "other"), b) for k, a, b in r], lambda r: [(k, a, b.replace("cvt.s.w $f0, $f0", "nop")) for k, a, b in r],
    lambda r: [(k, a.replace("mtc1 $s0, $f26", "mtc1 $s1, $f26"), b) for k, a, b in r], lambda r: [(k, a.replace("0x3e80", "0xzz"), b) for k, a, b in r],
    lambda r: [(k, a, b) for k, a, b in r if "nop" not in a], lambda r: [(k, a, b.replace("add.s $f0, $f0, $f2", "add.s $f0, $f0, $f6")) for k, a, b in r],
    lambda r: [(" ", a, a) for _, a, _ in r], lambda r: [(k, a, b.replace("$f2", "$f6")) for k, a, b in r],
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
    return [src, "update" if rng.random() < .95 else "g", [list(r) for r in rows], rng.choice(HEADERS)]


FUNCTIONS = {"scaled_blend_input.variants": args}
WRAPPERS = {"scaled_blend_input.variants": lambda s, n, r, h: variants(s, n, r, header=h)}
