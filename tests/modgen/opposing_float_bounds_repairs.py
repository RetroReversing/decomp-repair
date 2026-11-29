"""Generators for opposing_float_bounds_repairs: the module's own source (two `!(((*(f32*)(range+K)) - center) <= 1.5f)` checks around a
`center` local) with a spimdisasm-style target listing, and mutations of both that break each condition (registers, offsets, base,
intervening statements, limits, declarations)."""
from . import common

C = common.test_constants("opposing_float_bounds_repairs")
SOURCE = C["SOURCE"]


def assembly(*rows):
    return "\n".join(f"/* {i * 4:X} {0x80000000 + i * 4:08X} 00000000 */ {row}" for i, row in enumerate(rows))


TARGET_ROWS = [
    "lwc1 $f0, 0x28($s2)", "lwc1 $f2, 0xfc($s1)", "c.lt.s $f12, $f24", "sub.s $f4, $f0, $f2", "lwc1 $f2, 0xf0($s1)", "bc1t .L2",
    "sub.s $f2, $f2, $f0", "c.le.s $f2, $f0", "c.le.s $f4, $f0",
]
SRC_EDITS = [
    ("    lower = 1;", "    center = 0.0f;\n    lower = 1;"), ("    lower = 1;", "    *range = 0;\n    lower = 1;"), ("    lower = 1;", "    work();\n    lower = 1;"),
    ("    lower = 1;", "    external = 0;\n    lower = 1;"), ("    lower = 1;", "    if (positive) { upper = 2; }\n    lower = 1;"), ("    lower = 1;", "L:\n    lower = 1;"),
    ("0xFC", "0xF0"), ("0xF0", "0xFC"), ("<= 1.5f)) {\n        upper", "<= 2.5f)) {\n        upper"), ("(center - (*", "((*"), ("    f32 center;\n", ""),
    ("    f32 center;\n", "    f32 center;\n    f32 center;\n"), ("    f32 center;\n", "    float center;\n"), ("center = *((f32 *)(actor + 0x28));", "center = 1.0f;"),
    ("range) + 0xFC", "actor) + 0xFC"), ("    positive = 1;\n", ""), ("- center)", "- other)"), ("1.5f)) {\n        lower", "1.5f)) {\n        lower"),
    ("    int lower;\n", "    int lower;\n    float spare;\n"), ("    lower = 1;", "    spare = 1.0f;\n    lower = 1;"), ("    lower = 1;", "    repair_upper_delta = 1;\n    lower = 1;"),
    ("char *range", "char *range, f32 q"), ("0x28", "40"), ("0xF0", "240"), ("0xFC", "0x00FC"),
]
ASM_EDITS = [
    ("sub.s $f2, $f2, $f0", "sub.s $f2, $f2, $f1"), ("c.le.s $f4, $f0", "c.le.s $f6, $f0"), ("0xfc($s1)", "0xfc($s2)"), ("0xf0($s1)", "0xf8($s1)"),
    ("lwc1 $f2, 0xf0($s1)", "lwc1 $f0, 0xf0($s1)"), ("c.le.s $f2, $f0", "c.le.s $f9, $f0"), ("sub.s $f4, $f0, $f2", "sub.s $f4, $f2, $f0"),
    ("sub.s $f4, $f0, $f2", "sub.s $f2, $f0, $f2"), ("bc1t .L2", "nop"), ("c.lt.s $f12, $f24", "c.lt.s $f12, $f24\nnop\nnop\nnop\nnop\nnop\nnop\nnop"),
    ("0x28($s2)", "40($s2)"), ("lwc1", "lw"),
]


def target(rng):
    rows = list(TARGET_ROWS)
    r = rng.random()
    if r < .15:
        rows[0], rows[1] = rows[1].replace("0xfc", "0x28").replace("$f2", "$f0"), rows[0]
    asm = assembly(*rows)
    asm = common.mutate(rng, asm, ASM_EDITS, rounds=(0, 0, 0, 1, 1, 2))
    if rng.random() < .05:
        asm = ""
    return asm


def args(rng):
    src = common.mutate(rng, SOURCE, SRC_EDITS, rounds=(0, 0, 1, 1, 2))
    if rng.random() < .02:
        src = src.replace("}", "", 1)
    asm = target(rng)
    if rng.random() < .03:
        asm = None
    return [src, "f" if rng.random() < .97 else "g", asm]


FUNCTIONS = {"opposing_float_bounds_repairs.variants": args}
