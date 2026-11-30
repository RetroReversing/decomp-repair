"""Generators for wide_update_before_flags: the module test's byte-store/widened-update source and its measured rows, mutated
(offsets, casts, bases, qualifiers) and with edited rows (dropped, other registers, offsets, shuffled)."""
from decomprepair.wide_update_before_flags import variants

from . import common

C = common.test_constants("wide_update_before_flags")
SOURCE = C["SOURCE"]
LOAD, FIRST, SECOND = 'lwc1 $f0, 4($s1)', 'sb $zero, 12($s1)', 'sb $v0, 8($s1)'
WIDE = ['lui $at, %hi(offset)', 'ldc1 $f2, %lo(offset)($at)', 'cvt.d.s $f0, $f0', 'add.d $f0, $f0, $f2']
WRITE = ['cvt.s.d $f0, $f0', 'swc1 $f0, 4($s1)']
SET = 'addiu $v0, $zero, 1'
ROWS = [(' ', SET, SET), (' ', LOAD, LOAD), ('o', '', FIRST), ('o', '', SECOND), *((' ', l, l) for l in WIDE),
        ('o', FIRST, ''), ('o', SECOND, ''), *((' ', l, l) for l in WRITE)]
EDITS = [
    ("state) + 8", "other) + 8"), ("state) + 8", "state) + 6"), ("extern double", "extern volatile double"), ("extern double", "extern const double"),
    ("extern double", "extern float"), ("+ offset", "+ different"), ("    *((unsigned char", "    if (enabled)\n    *((unsigned char"),
    ("unsigned char", "u8"), ("signed char", "s8"), ("(float)", "(f32)"), ("((double)", "((f64)"), ("0U;", "0;"), ("= 1;", "= 1U;"), ("+ 12", "+ 16"),
    ("+ 4)", "+ 6)"), ("+ offset );", "+ offset );\n    use(state);"), ("{\n", "{\n    int x;\n"), ("{\n", "{\n    x = 1; // c\n"), ("(*((float *)", "( *((float *)"),
    ("adjust", "step"), ("0U;\n", "0U;  /* c */\n"), ("= (float)", "=  (float)"), ("*((float *) (((char *) state) + 4)) = (float)", "    *((float *) (((char *) state) + 4)) = (float)"),
]
HEADERS = ["", "", "", "", "typedef volatile f32 g;", "typedef volatile double f64;", "#define offset 1", "#define state 2", "extern double offset;", "typedef volatile u8 u8;"]
ROW_EDITS = [
    lambda r: r[1:], lambda r: r[:-1], lambda r: [(k, a.replace("$s1", "$s2"), b.replace("$s1", "$s2")) for k, a, b in r[:2]] + r[2:],
    lambda r: [(k, a.replace("12", "6"), b.replace("12", "6")) for k, a, b in r], lambda r: [(k, a.replace("8(", "6("), b.replace("8(", "6(")) for k, a, b in r],
    lambda r: [(k, a.replace("offset", "other"), b.replace("offset", "other")) for k, a, b in r], lambda r: r[:2] + r[3:4] + r[2:3] + r[4:],
    lambda r: r[:1] + [(k, a.replace("$f0", "$f4"), b) for k, a, b in r[1:2]] + r[2:], lambda r: [(k, a, b.replace("add.d", "sub.d")) for k, a, b in r],
    lambda r: [(" ", "nop", "nop")] + r, lambda r: r[1:] + r[:1], lambda r: [("o", "", b) if i == 2 else (k, a, b) for i, (k, a, b) in enumerate(r)],
    lambda r: r[:8] + [("o", "sb $v0, 8($s1)", ""), ("o", FIRST, "")] + r[10:], lambda r: [(k, a.replace("$zero", "$v1"), b) for k, a, b in r[8:9]] + r[:8] + r[9:],
    lambda r: [(k, a.replace("addiu $v0, $zero, 1", "addiu $v0, $zero, 2"), b) for k, a, b in r[:1]] + r[1:],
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


FUNCTIONS = {"wide_update_before_flags.variants": args}
WRAPPERS = {"wide_update_before_flags.variants": lambda s, n, r, h: variants(s, n, r, header=h)}
