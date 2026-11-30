"""Generators for projection_gain: the module test's gain-holder source with its demand and donor rows, mutated (literal, offset, callees,
holders, macros, typedefs) and with edited rows (dropped donors, other registers, longer or shorter windows, odd numbers)."""
from decomprepair.projection_gain import variants

from . import common

C = common.test_constants("projection_gain")
SOURCE = C["SOURCE"]


def sequence(register, *, donor=False, high="0x3f00", low="0", offset="0x18"):
    first = f'mul.s $f0, {register}, $f0' if donor else f'mul.s $f0, $f0, {register}'
    second = f'mul.s {register}, {register}, $f0' if donor else first
    return [
        f'lui $at, {high}', f'ori $at, $at, {low}', f'mtc1 $at, {register}', 'nop',
        f'swc1 {register}, {offset}($s0)', 'jal sine', 'nop', first, 'jal cosine', 'nop', second,
        'jal use',
    ]


def base_rows(demand="$f20", donor="$f26"):
    d = [(' ' if a == b else 'r', a, b) for a, b in zip(sequence('$f26'), sequence(demand))]
    return d + [(' ', op, op) for op in sequence(donor, donor=True)]


EDITS = [
    ("0.5f", "0.25f"), ("0.5f", "0.5F"), ("0.5f", "0.50f"), ("0.5f", "1e"), ("0.5f", "1.0f"), ("0x18", "0x20"), ("0x18", "0x1C"), ("cosine(angle)", "other(angle)"),
    ("sine(angle)", "other(angle)"), ("float gain;", "int gain;"), ("float gain;", "f32 gain;"), ("float gain;", "float gain, g2;"), ("float x;", "int x;"),
    ("gain = gain * cosine(angle);", "gain = gain * cosine(angle); gain = 0.5f;"), ("use(x, gain);", "use(x, gain, &gain);"), ("use(x, y);", "use(x, y, gain);"),
    ("        x = sine(angle) * 0.5f;", "        gain = 1.0f;\n        x = sine(angle) * 0.5f;"), ("* 0.5f;\n        y", "* 0.5f; y"), ("float sine(float);", "float sine(float);\ntypedef int f32;"),
    ("float sine(float);", "float sine(float);\ntypedef volatile float f32;"), ("float sine(float);", "float sine(float);\ntypedef float f32;"), ("float sine(float);", "#define gain 1\nfloat sine(float);"),
    ("float sine(float);", "#define float double\nfloat sine(float);"), ("0x18))) = 0.5f", "0x18))) = 0.5f /* c */"), ("    float y;\n", "    float y;\n    float gain2;\n"),
    ("x = sine(angle) * 0.5f", "x = sine(angle, 1) * 0.5f"), ("0.5f", "0.5"), ("= gain;\n        x", "= gain;\n    l: x"),
    ("*((f32 *) (((char *) record) + 0x18)) = 0.5f", "*((f32 *) (((char *) record) + 0x18)) = 0.5f"), ("gain = 0.5f;", "gain = 0.5f;\n        lbl: "),
]
HEADERS = ["", "", "", "", "typedef volatile f32 g;", "#define record r", "extern volatile float gain;"]
ROW_EDITS = [
    lambda r: r[:12], lambda r: r[12:], lambda r: r[:-1], lambda r: r[1:], lambda r: base_rows("$f24"), lambda r: base_rows("$f20", "$f24"), lambda r: base_rows("$f26", "$f26"),
    lambda r: [(k, a.replace("0x3f00", "0x3e80"), b) for k, a, b in r], lambda r: [(k, a, b.replace("0x3f00", "0x3e80")) for k, a, b in r], lambda r: [(k, a.replace("0x18", "0x20"), b) for k, a, b in r],
    lambda r: [(k, a, b.replace("0x18", "0x20")) for k, a, b in r[:12]] + r[12:], lambda r: [(k, a.replace("jal cosine", "jal sine"), b) for k, a, b in r[:12]] + r[12:],
    lambda r: [(k, a.replace("jal cosine", "jal other"), b) for k, a, b in r[12:]] and r[:12] + [(k, a.replace("jal cosine", "jal other"), b.replace("jal cosine", "jal other")) for k, a, b in r[12:]],
    lambda r: [(k, a.replace("mul.s", "add.s"), b) for k, a, b in r], lambda r: [(k, a, b.replace("mul.s", "add.s")) for k, a, b in r],
    lambda r: [(k, a.replace("ori $at, $at, 0", "ori $at, $at, 0x"), b) for k, a, b in r], lambda r: [(k, a.replace("0x3f00", "0xzz"), b) for k, a, b in r],
    lambda r: [(k, a.replace("0x18($s0)", "0xx($s0)"), b.replace("0x18($s0)", "0xx($s0)")) for k, a, b in r], lambda r: [(k, a.replace("ori $at, $at, 0", "ori $at, $at, 08"), b) for k, a, b in r],
    lambda r: r[:4] + r[5:], lambda r: r[:5] + r[6:], lambda r: r[:6] + [(" ", "nop", "nop")] * 3 + r[6:], lambda r: [(k, a, b) for k, a, b in r if a != "jal use"],
    lambda r: r + base_rows("$f22", "$f28"), lambda r: [(k, a, "") for k, a, b in r[:3]] + r[3:],
]


def args(rng):
    src = common.mutate(rng, SOURCE, EDITS, rounds=(0, 0, 0, 1, 1, 2))
    if rng.random() < .02:
        src = src.replace("}", "", 1)
    rows = [tuple(r) for r in base_rows()]
    for _ in range(rng.choice((0, 0, 0, 1, 1, 2))):
        try:
            rows = [tuple(r) for r in rng.choice(ROW_EDITS)(rows)]
        except (IndexError, ValueError):
            pass
    return [src, "reduce" if rng.random() < .95 else "g", [list(r) for r in rows], rng.choice(HEADERS)]


FUNCTIONS = {"projection_gain.variants": args}
WRAPPERS = {"projection_gain.variants": lambda s, n, r, h: variants(s, n, r, header=h)}
