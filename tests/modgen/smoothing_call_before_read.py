"""Generators for smoothing_call_before_read: the module test's smoothing source (with its header) and its record-read source, each
with their measured rows, mutated (offsets, scales, arguments, escapes) and with edited rows."""
from decomprepair.smoothing_call_before_read import variants

from . import common

C = common.test_constants("smoothing_call_before_read")
HEADER = C["HEADER"]
SOURCE = C["SOURCE"]
RECORD_SOURCE = C["RECORD_SOURCE"]
ROWS = [
    ('>', '', 'lwc1 $f20, 0x50($s1)'), (' ', 'jal sample', 'jal sample'), (' ', 'addiu $a2, $zero, 3', 'addiu $a2, $zero, 3'),
    (' ', 'lui $at, 0x3e4c', 'lui $at, 0x3e4c'), (' ', 'ori $at, $at, 0xcccd', 'ori $at, $at, 0xcccd'), ('r', 'mtc1 $at, $f6', 'mtc1 $at, $f4'),
    (' ', 'nop', 'nop'), ('r', 'mul.s $f24, $f0, $f6', 'mul.s $f0, $f0, $f4'), ('o', 'lwc1 $f0, 0x50($s1)', ''), ('r', 'sub.s $f2, $f24, $f0', 'sub.s $f0, $f0, $f20'),
]
RECORD_ROWS = [
    (' ', 'lwc1 $f12, 8($s2)', 'lwc1 $f12, 8($s2)'), ('>', '', 'lw $s0, 20($s2)'), (' ', 'nop', 'nop'), (' ', 'jal cosine', 'jal cosine'), (' ', 'nop', 'nop'),
    (' ', 'nop', 'nop'), (' ', 'mul.s $f0, $f26, $f0', 'mul.s $f0, $f26, $f0'), ('<', 'lw $a0, 20($s2)', ''), (' ', 'mtc1 $s6, $f16', 'mtc1 $s6, $f16'),
    ('r', 'lhu $v0, 4($a0)', 'lhu $v0, 4($s0)'), (' ', 'add.s $f16, $f16, $f0', 'add.s $f16, $f16, $f0'), (' ', 'andi $v0, $v0, 0x20', 'andi $v0, $v0, 0x20'),
    (' ', 'mfc1 $s6, $f16', 'mfc1 $s6, $f16'), (' ', 'nop', 'nop'),
]
EDITS = [
    ("0x50", "0x48"), ("3) * 0.2f", "3) * 0.25f"), ("sample(input", "sample(old"), ("f32 old, result;", "f32 old;\n    volatile f32 result;"), ("old =", "use(&old);\n    old ="),
    ("f32 old, result;", "float old, result;"), ("sample(input, 2, 3)", "sample(input)"), ("sample(input, 2, 3)", "sample()"), ("sample(input, 2, 3)", "sample(input, -2, 0x3)"),
    ("0.3f", "0.5f"), ("(-0.2f)", "(-0.3f)"), ("-0.2f;", "-0.25f;"), ("    old = ", "    // c\n    old = "), ("{\n", "{\n    x = 1;\n"), ("adjust", "step"),
    ("result = (((", "result = (( ("), ("+ old;", "+ old; "), ("<", "<="), ("f32 old, result;", "f32 result;\n    f32 old;"), ("0.2f)", "0.2F)"),
    ("0x20", "0x40"), ("object) + 20", "object) + 24"), ("record = *((void **)", "register_slot(&record);\n    record = *((void **)"), ("object) + 8", "record) + 8"),
    ("float z;", "float z, w;"), ("void *record;", "void *record; int k;"), ("emit(z);", "emit(z, record);"), ("z += phase", "z += record"), ("unsigned short", "u16"),
    ("z = 0.0f;", "z = 0.0f; z = z;"), ("if (!((", "if (k && !(("), ("& 0x20", "& 0x20U"), ("cosine(*", "cosine(1 + *"), ("(phase)", "(phase) "), ("void *record;\n", ""),
]
HEADERS = [HEADER, HEADER, HEADER, "", "typedef volatile f32 g;", "typedef volatile float f32;", "#define old 1", "#define result 2", "volatile f32 z;", "typedef volatile u16 u16;",
           "float cosine(float angle);\n", "#define record 4"]
ROW_EDITS = [
    lambda r: r[1:], lambda r: r[:-1], lambda r: r[2:], lambda r: r[:8], lambda r: [(k, a.replace("0x50", "0x48"), b.replace("0x50", "0x48")) for k, a, b in r],
    lambda r: [(k, a.replace("0x3e4c", "0x3e4d"), b) for k, a, b in r], lambda r: [(k, a.replace("0x20", "0x40"), b.replace("0x20", "0x40")) for k, a, b in r],
    lambda r: [(k, a.replace("20(", "24("), b.replace("20(", "24(")) for k, a, b in r], lambda r: [(k, a.replace("$a0", "$a1"), b) for k, a, b in r],
    lambda r: [(k, a, b.replace("$s0", "$s8")) for k, a, b in r], lambda r: [(k, a.replace("sample", "other"), b.replace("sample", "other")) for k, a, b in r],
    lambda r: [(k, a.replace("cosine", "sine"), b.replace("cosine", "sine")) for k, a, b in r], lambda r: [(k, a.replace("$f24", "$f2"), b) for k, a, b in r],
    lambda r: [(k, a, b) if k != "o" else ("o", a, "nop") for k, a, b in r], lambda r: [(" " if k == ">" else k, a, b) for k, a, b in r],
    lambda r: [("i", a, b) if i == 7 else (k, a, b) for i, (k, a, b) in enumerate(r)], lambda r: [(k, a, b.replace("lhu $v0, 4($s0)", "lhu $v0, 4($s1)")) for k, a, b in r],
    lambda r: [(k, a, "") if "andi" in a else (k, a, b) for k, a, b in r], lambda r: [(k, a, b) for k, a, b in r if "nop" not in a],
    lambda r: [(k, a.replace("lhu", "lw"), b) for k, a, b in r], lambda r: [(k, a, b) if "mul.s" not in a else (k, a.replace("mul.s $f0, $f26", "mul.s $f0, $f2"), b) for k, a, b in r],
]


def args(rng):
    record = rng.random() < .45
    src = common.mutate(rng, RECORD_SOURCE if record else SOURCE, EDITS, rounds=(0, 0, 0, 1, 1, 2))
    if rng.random() < .02:
        src = src.replace("}", "", 1)
    rows = [tuple(r) for r in (RECORD_ROWS if record else ROWS)]
    if rng.random() < .1:
        rows = [tuple(r) for r in (ROWS if record else RECORD_ROWS)]
    for _ in range(rng.choice((0, 0, 0, 1, 1, 2))):
        try:
            rows = [tuple(r) for r in rng.choice(ROW_EDITS)(rows)]
        except (IndexError, ValueError):
            pass
    header = HEADER if not record and rng.random() < .85 else rng.choice(HEADERS)
    return [src, "adjust" if rng.random() < .95 else "step", [list(r) for r in rows], header]


FUNCTIONS = {"smoothing_call_before_read.variants": args}
WRAPPERS = {"smoothing_call_before_read.variants": lambda s, n, r, h: variants(s, n, r, header=h)}
