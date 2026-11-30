"""Generators for saved_range_probe: the module test's saved-lifetime/probe source and its measured rows, mutated (offsets, callees,
extra uses, qualifiers) and with edited rows (registers, offsets, dropped comparisons)."""
from decomprepair.saved_range_probe import variants

from . import common

C = common.test_constants("saved_range_probe")
SOURCE = C["SOURCE"]
ROWS = [
    (' ', 'lwc1 $f20, 0x58($s1)', 'lwc1 $f20, 0x58($s1)'),
    (' ', 'jal rebuild', 'jal rebuild'),
    (' ', 'nop', 'nop'),
    (' ', 'swc1 $f20, 0x58($s1)', 'swc1 $f20, 0x58($s1)'),
    (' ', 'jal sample', 'jal sample'),
    (' ', 'nop', 'nop'),
    ('r', 'mov.s $f20, $f0', 'mov.s $f4, $f0'),
    ('r', 'c.le.s $f20, $f2', 'c.le.s $f4, $f2'),
    (' ', 'nop', 'nop'),
    ('r', 'c.le.s $f0, $f20', 'c.le.s $f0, $f4'),
]
EDITS = [
    ("0x58", "0x5C"), ("rebuild(record)", "update(record)"), ("report(upper, lower)", "report(upper, lower, saved)"), ("sample(input)", "sample(probe)"),
    ("rebuild(record)", "rebuild(record, &saved)"), ("f32 saved, probe;", "float saved, probe;"), ("f32 saved, probe;", "f32 saved; int probe;"),
    ("0.125f", "0.25f"), ("(-0.125f)", "(-0.5f)"), ("<= 0.125f", "< 0.125f"), (">= (-", ">  (-"), ("    lower = 1;", "    saved = 2.0f;\n    lower = 1;"),
    ("    probe = sample", "    saved = 0.0f;\n    probe = sample"), ("    report(", "    saved = 1.0f;\n    report("), ("upper = 0;", "upper = 0; probe = 1.0f;"),
    ("{\n    f32", "{\n    int x;\n    f32"), ("    rebuild(", "    rebuild2(); rebuild("), ("rebuild(record);\n", "rebuild(record);\n    mark = 1;\n"),
    ("adjust", "step"), ("    upper = 1;", "    upper = 1; // c"), ("saved = *", "saved  = *"), ("    saved = *", "    if (x) {\n    saved = *"),
]
HEADERS = ["", "", "", "", "typedef volatile f32 g;", "typedef volatile float f32;", "#define saved 1", "#define probe 2", "volatile f32 probe;", "extern f32 saved;"]
ROW_EDITS = [
    lambda r: r[:-1], lambda r: [(k, a.replace("0x58", "0x5C"), b.replace("0x58", "0x5C")) for k, a, b in r[:1]] + r[1:],
    lambda r: [(k, a.replace("$f20", "$f22"), b) for k, a, b in r[:4]] + r[4:], lambda r: [(k, a.replace("rebuild", "update"), b.replace("rebuild", "update")) for k, a, b in r],
    lambda r: [(k, a, b) for k, a, b in r if a != "jal rebuild"], lambda r: r[:6] + [(k, a, b.replace("$f4", "$f5")) for k, a, b in r[6:7]] + r[7:],
    lambda r: r[:7] + [(k, a, b.replace("$f4", "$f6")) for k, a, b in r[7:8]] + r[8:], lambda r: r[:3] + [(k, a, "") for k, a, b in r[3:4]] + r[4:],
    lambda r: r[:1] + r[2:], lambda r: [(" ", a, b) for _, a, b in r[:1]] + r[1:], lambda r: r[:4] + r[5:], lambda r: r[:9] + [("r", "c.le.s $f0, $f22", "c.le.s $f0, $f4")],
    lambda r: r[:8] + r[9:], lambda r: [("x", "", "nop")] + r, lambda r: [(k, a.replace("$f0, $f20", "$f0, $f2"), b) for k, a, b in r],
    lambda r: r[:6] + [("r", "mov.s $f20, $f0", "mov.s $f14, $f0")] + r[7:], lambda r: r[:3] + [("r", "jal other", "jal other")] + r[3:],
    lambda r: r[:1] + [("r", "jal other", "jal other")] + r[1:],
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


FUNCTIONS = {"saved_range_probe.variants": args}
WRAPPERS = {"saved_range_probe.variants": lambda s, n, r, h: variants(s, n, r, header=h)}
