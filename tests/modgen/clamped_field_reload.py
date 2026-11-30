"""Generators for clamped_field_reload: the module test's clamp source and measured rows, mutated (offsets, names, scaling, qualifiers)
and with edited rows (dropped, other registers, other offsets)."""
from decomprepair.clamped_field_reload import variants

from . import common

C = common.test_constants("clamped_field_reload")
SOURCE = C["SOURCE"]
ROWS = [
    (' ', 'bc1tl .Lfinish', 'bc1tl .Lfinish'),
    (' ', 'swc1 $f6, 0x48($s1)', 'swc1 $f6, 0x48($s1)'),
    ('<', 'lwc1 $f26, 0x48($s1)', ''),
    (' ', 'lui $at, %hi(balance)', 'lui $at, %hi(balance)'),
    (' ', 'lwc1 $f0, %lo(balance)($at)', 'lwc1 $f0, %lo(balance)($at)'),
    ('>', '', 'lwc1 $f2, 0x48($s1)'),
    ('r', 'sub.s $f0, $f0, $f26', 'sub.s $f0, $f0, $f2'),
    (' ', 'swc1 $f0, %lo(balance)($at)', 'swc1 $f0, %lo(balance)($at)'),
]
EDITS = [
    ("0x48", "0x58"), ("balance", "weight"), ("f32 axis,", "int axis,"), ("((axis - old)", "(((axis * 2.5f) - old)"), ("observe(axis)", "observe(&axis)"),
    ("0.8f", "0.75f"), ("82.8f", "80.5f"), ("(-82.8f)", "(-81.0f)"), ("f32 old", "float old"), ("extern f32", "extern volatile f32"),
    ("result = ((", "result  = (("), ("balance -=", "balance  -="), ("    observe(axis);", "    observe(axis); /* c */"),
    ("    observe(axis);", "    observe(old); observe(axis);"), ("f32 axis, old, result;", "f32 axis, old, result, repair_saved_axis;"),
    ("    result = ", "    // note\n    result = "), ("} else if", "}\n    else if"), ("axis = input;", "axis = input; axis = 1.0f;"),
    ("f32 axis, old, result;", "f32 old, result;"), ("adjust", "step"), ("balance -= *((f32 *) (((char *) record) + 0x48));", "balance -= *((f32 *) (((char *) record) + 0x48));\n    x = *((void **) (record + 4));"),
]
HEADERS = ["", "", "", "", "typedef volatile f32 g32;", "typedef volatile float f32;", "#define axis 1", "#define balance 2", "volatile f32 axis;", "#undef old"]
ROW_EDITS = [
    lambda r: r[:-1], lambda r: r[:6], lambda r: [(k, a.replace("0x48", "0x4c"), b) for k, a, b in r[:3]] + r[3:],
    lambda r: [(k, a.replace("$f26", "$f24"), b) for k, a, b in r], lambda r: [(" ", a, b) for _, a, b in r], lambda r: r[:2] + [(" ", a, b) for _, a, b in r[2:3]] + r[3:],
    lambda r: [(k, a.replace("%lo(balance)", "%lo(weight)"), b) for k, a, b in r[7:]] and r[:7] + [(" ", "swc1 $f0, %lo(weight)($at)", "swc1 $f0, %lo(weight)($at)")],
    lambda r: r[:5] + [("x", "", "lwc1 $f26, 0x48($s1)")] + r[6:], lambda r: r[:6] + [("r", "sub.s $f0, $f0, $f24", "sub.s $f0, $f0, $f2")] + r[7:],
    lambda r: [("nop" if i == 0 else k, "nop" if i == 0 else a, b) for i, (k, a, b) in enumerate(r)], lambda r: [("i", "nop", "nop")] + r,
    lambda r: [(k, a.replace("0x48", "72"), b.replace("0x48", "0x48")) for k, a, b in r], lambda r: [(k, a, b) for k, a, b in r if k != "r"],
    lambda r: r[:3] + [(" ", "nop", "nop")] + r[3:],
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


FUNCTIONS = {"clamped_field_reload.variants": args}
WRAPPERS = {"clamped_field_reload.variants": lambda s, n, r, h: variants(s, n, r, header=h)}
