"""Generators for balanced_sign_field_clamp: the module test's source (typed sign field, axis save, clamp) with its measured sign and clamp
rows, both mutated (offsets, symbols, registers, qualifiers, scopes) and with edited rows."""
from decomprepair.balanced_sign_field_clamp import variants

from . import common

C = common.test_constants("balanced_sign_field_clamp")
SOURCE = C["SOURCE"]
AXIS = 'lwc1 $f26, 0x14($s1)'
ADDR = 'lui $at, %hi(heading)'
VALUE = 'lwc1 $f0, %lo(heading)($at)'
WRITE = 'swc1 $f0, %lo(heading)($at)'
SUB = 'sub.s $f0, $f0, $f26'
POINTER = 'lw $v0, 0x20($s2)'
SIGN_ROWS = [
    (' ', AXIS, AXIS), ('o', '', ADDR), ('>', '', VALUE), ('o', '', SUB), (' ', POINTER, POINTER), (' ', ADDR, ADDR), ('o', '', WRITE),
    ('i', VALUE, 'lwc1 $f2, 0x18($v0)'), ('<', 'lwc1 $f4, 0x18($v0)', ''), ('o', SUB, ''), ('r', 'mtc1 $zero, $f2', 'mtc1 $zero, $f0'),
    (' ', 'nop', 'nop'), ('r', 'c.le.s $f4, $f2', 'c.le.s $f2, $f0'), ('o', ADDR, 'nop'), ('o', WRITE, ''),
    ('i', 'bc1f .Lother', 'bc1f .Llater'), (' ', 'nop', 'nop'),
]
CLAMP_LOAD = 'lwc1 $f0, 0x24($s1)'
HI, LO, MOVE = 'lui $at, 0xbe80', 'ori $at, $at, 0', 'mtc1 $at, $f2'
CLAMP_ROWS = [
    ('o', CLAMP_LOAD, ''), (' ', HI, HI), (' ', LO, LO), (' ', MOVE, MOVE), ('o', 'nop', CLAMP_LOAD), (' ', 'c.lt.s $f0, $f2', 'c.lt.s $f0, $f2'),
    (' ', 'nop', 'nop'), (' ', 'nop', 'nop'), (' ', 'bc1tl .Lfinish', 'bc1tl .Lfinish'), (' ', 'swc1 $f2, 0x24($s1)', 'swc1 $f2, 0x24($s1)'),
]
ROWS = SIGN_ROWS + CLAMP_ROWS + [(' ', 'nop', 'nop')]

EDITS = [
    ("0x18", "0x1c"), ("0x18", "0x1a"), ("0x20", "0x28"), ("0x14", "0x10"), ("0x24", "0x28"), ("extern f32 heading;", "extern volatile f32 heading;"),
    ("typedef float f32;", "typedef double f32;"), ("typedef float f32;", "typedef  float  f32;"), ("0.25f", "0.5f"), ("-0.25f", "-0.5f"),
    ("<= 0.0f", "<= 0.0F"), ("f32 axis;", "float axis;"), ("f32 axis;", "int axis;"), ("f32 value;", "f32 value;\n    f32 value;"),
    ("heading -= axis;", "heading -= axis; // c"), ("    axis = saved; }", "    axis = saved; }\n    hint2();"), ("{ f32 saved = axis;", "{ f32 other = axis;"),
    ("void adjust", "#define char c\nvoid adjust"), ("void adjust", "#define f32 float\nvoid adjust"), ("(char *) state", "(char*) state"), ("sample = *", "sample=*"),
    ("    f32 bound;", "    f32 bound;\n    f32 other;"), ("RepairSignRecord", "x"), ("void adjust", "int RepairSignRecord;\nvoid adjust"),
    ("void adjust(void *state", "void adjust(char *state"), ("(f32 *) (((char *) record) + 0x14)", "(f32 *) (((char *) record) + 0x15)"),
    ("value = ", "report(&bound);\n    value = "), ("    value =", "    use(&value);\n    value ="),
]
HEADERS = ["", "", "", "", "typedef volatile s32 g;", "#define axis a", "#define sample s", "extern volatile f32 other;"]
ROW_EDITS = [
    lambda r: r[1:], lambda r: r[:-1], lambda r: r[:17], lambda r: r[17:],
    lambda r: [(k, a.replace("0x18", "0x1c"), b.replace("0x18", "0x1c")) for k, a, b in r],
    lambda r: [(k, a.replace("0x14($s1)", "0x18($s1)"), b) for k, a, b in r],
    lambda r: [(k, a, b.replace("$f26", "$f24")) for k, a, b in r], lambda r: [(k, a.replace("$f26", "$f24"), b) for k, a, b in r],
    lambda r: [(k, a.replace("heading", "other"), b) for k, a, b in r], lambda r: [(k, a, b.replace("bc1f .Llater", "bc1t .Llater")) for k, a, b in r],
    lambda r: [(k, a.replace("bc1f", "bc1t"), b) for k, a, b in r], lambda r: [(k, a.replace("0xbe80", "0xbe00"), b.replace("0xbe80", "0xbe00")) for k, a, b in r],
    lambda r: [(k, a.replace("0x24", "0x28"), b.replace("0x24", "0x28")) for k, a, b in r], lambda r: [(k, a, b) for k, a, b in r if a != "nop"],
    lambda r: [(" ", "nop", "nop")] * 40 + r, lambda r: r[:20] + [(" ", "nop", "nop")] * 3 + r[20:], lambda r: r + r,
    lambda r: [(k, a.replace("lw $v0, 0x20($s2)", "lw $v0, 0x24($s2)"), b.replace("lw $v0, 0x20($s2)", "lw $v0, 0x24($s2)")) for k, a, b in r],
    lambda r: [(k, a.replace("0x24($s1)", "0x2x($s1)"), b) for k, a, b in r], lambda r: [(k, a.replace("0xbe80", "0xzz"), b) for k, a, b in r],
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
    budget = rng.choice([None] * 12 + [1, 32, 200, 300, 400, 500, 700, 4096])
    return [src, "adjust" if rng.random() < .95 else "g", [list(r) for r in rows], rng.choice(HEADERS), budget]


FUNCTIONS = {"balanced_sign_field_clamp.variants": args}
WRAPPERS = {"balanced_sign_field_clamp.variants": lambda s, n, r, h, m: variants(s, n, r, header=h, max_bytes=m)}
