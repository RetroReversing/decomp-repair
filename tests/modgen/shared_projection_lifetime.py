"""Generators for shared_projection_lifetime: the module test's seed/projection source and its measured rows, mutated (offsets,
literals, callees, extra uses, escapes) and with edited rows (branch targets, registers, dropped lines)."""
from decomprepair.shared_projection_lifetime import variants

from . import common

C = common.test_constants("shared_projection_lifetime")
SOURCE = C["SOURCE"]
ROWS = [
    (' ', 'lui $at, 0x3e4c', 'lui $at, 0x3e4c'),
    (' ', 'ori $at, $at, 0xcccd', 'ori $at, $at, 0xcccd'),
    ('r', 'mtc1 $at, $f26', 'mtc1 $at, $f20'),
    (' ', 'nop', 'nop'),
    ('r', 'swc1 $f26, 0x4c($s1)', 'swc1 $f20, 0x4c($s1)'),
    (' ', 'jal sine', 'jal sine'),
    (' ', 'nop', 'nop'),
    ('r', 'mul.s $f0, $f26, $f0', 'mul.s $f0, $f20, $f0'),
    (' ', 'jal cosine', 'jal cosine'),
    (' ', 'nop', 'nop'),
    ('r', 'mul.s $f26, $f26, $f0', 'mul.s $f26, $f20, $f0'),
    ('r', 'mtc1 $zero, $f12', 'mtc1 $zero, $f4'),
    ('i', 'bnez $v0, 0x10', 'bnez $v0, 0x14'),
    ('r', 'mov.s $f26, $f12', 'mov.s $f20, $f4'),
]
EDITS = [
    ("0x4C", "0x50"), ("0.2f", "0.25f"), ("0.2f", "0.2F"), ("sine(angle)", "sine(output)"), ("emit(horizontal);", "emit(horizontal, &output);"),
    ("return output;", "return output + seed;"), ("f32 seed;", "float seed;"), ("f32 output;", "int output;"), ("f32 horizontal;", "f32 horizontal, spare;"),
    ("seed = 0.0f;", "seed = 0.0F;"), ("seed = 0.0f;", "seed = 1.0f;"), ("goto shared;", "goto zero_entry;"), ("shared:", "other:"), ("0.2f", "1e3f"),
    ("0.2f", "400000000000000000000000000000000000000.0f"), ("cosine", "sine"), ("    emit(horizontal);", "    emit(horizontal); emit(seed);"),
    ("adjust", "step"), ("{\n", "{\n    int x;\n"), ("    seed = 0.2f;", "    seed = 0.2f; /* c */"), ("    return output;", "    output = 1.0f;\n    return output;"),
    ("    if (choose) goto zero_entry;\n", ""), ("    horizontal =", "    while (x) { horizontal ="), ("*((f32 *) (((char *) record) + 0x4C)) = seed;", "*((f32 *) (((char *) record) + 0x4C)) = seed; seed = seed;"),
    ("f32 output;\n", "f32 output;\n    f32 seed2;\n"), ("(angle);\n    emit", "(angle);\n    seed = 1.0f;\n    emit"),
]
HEADERS = ["", "", "", "", "typedef volatile f32 g;", "typedef volatile float f32;", "#define seed 1", "#define output 2", "volatile f32 horizontal;", "extern f32 seed;"]
ROW_EDITS = [
    lambda r: r[:-1], lambda r: [(k, a.replace("0x10", "0x14"), b) for k, a, b in r[:12]] + r[12:], lambda r: r[:12] + [("i", "bnez $v0, 0x14", "bnez $v0, 0x10")] + r[13:],
    lambda r: [(k, a.replace("0x3e4c", "0x3e4d"), b) for k, a, b in r[:1]] + r[1:], lambda r: [(k, a.replace("0xcccd", "0xcccc"), b) for k, a, b in r[1:2]] + r[:1] + r[2:],
    lambda r: [(k, a.replace("$f26", "$f24"), b) for k, a, b in r], lambda r: [(k, a, b.replace("$f20", "$f26")) for k, a, b in r[4:5]] + r[:4] + r[5:],
    lambda r: [(k, a.replace("jal cosine", "jal sine"), b.replace("jal cosine", "jal sine")) for k, a, b in r],
    lambda r: r[:10] + [("r", "mul.s $f26, $f26, $f0", "mul.s $f26, $f22, $f0")] + r[11:], lambda r: r[:11] + r[12:], lambda r: r[:2] + [(k, a, b) for k, a, b in r[3:]],
    lambda r: [(k, a.replace("0x4c", "0x50"), b.replace("0x4c", "0x50")) for k, a, b in r], lambda r: r[1:], lambda r: [("x", "", "nop")] + r,
    lambda r: r[:12] + [("i", "bnez $v0, 0x10 [bytes 3c0140]", "bnez $v0, 0x14")] + r[13:], lambda r: r[:7] + [(k, a, b) for k, a, b in r[8:]],
    lambda r: r[:13] + [("r", "mov.s $f26, $f12", "mov.s $f22, $f4")], lambda r: r[:11] + [("r", "nop", "nop")] + r[12:],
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


FUNCTIONS = {"shared_projection_lifetime.variants": args}
WRAPPERS = {"shared_projection_lifetime.variants": lambda s, n, r, h: variants(s, n, r, header=h)}
