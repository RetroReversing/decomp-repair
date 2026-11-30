"""Generators for balanced_clamp_predicates: the module test's clamp-plus-tolerance source (one and two clamps) with the measured clamp and
predicate rows, mutated (bounds, offsets, locals, escapes, macros) and with edited rows; and the split-register clamp's source with its swapped
bound rows."""
import ast
from pathlib import Path

from decomprepair.balanced_clamp_predicates import split_register_variants, variants

from . import common

C = common.test_constants("balanced_clamp_predicates")
SOURCE = C["SOURCE"]


def _rows(module):
    tree = ast.parse((Path(__file__).resolve().parent.parent / f"test_{module}.py").read_text())
    for node in tree.body:
        if isinstance(node, ast.Assign) and getattr(node.targets[0], "id", "") == "ROWS":
            return ast.literal_eval(node.value)


PREDICATE_ROWS = _rows("balanced_float_predicate_return")
LOAD = 'lwc1 $f0, 8($s1)'
CLAMP_ROWS = [
    ('o', LOAD, ''), (' ', 'lui $at, 0xbf00', 'lui $at, 0xbf00'), (' ', 'ori $at, $at, 0', 'ori $at, $at, 0'), (' ', 'mtc1 $at, $f2', 'mtc1 $at, $f2'),
    ('o', 'nop', LOAD), (' ', 'c.lt.s $f0, $f2', 'c.lt.s $f0, $f2'), (' ', 'nop', 'nop'), (' ', 'nop', 'nop'), (' ', 'bc1tl .Llower', 'bc1tl .Llower'),
    (' ', 'swc1 $f2, 8($s1)', 'swc1 $f2, 8($s1)'),
]
_start, _end = SOURCE.index('    current ='), SOURCE.index('    upper = 1;')
_second = SOURCE[_start:_end].replace('current', 'another').replace('bound', 'other_bound').replace('record) + 8', 'record) + 12').replace('0.5f', '0.25f')
TWO_SOURCE = (SOURCE[:_end] + _second + SOURCE[_end:]).replace('    int upper;', '    f32 another;\n    f32 other_bound;\n    int upper;')
CLAMP_ROWS_2 = [(m, a.replace('0xbf00', '0xbe80').replace('8($s1)', '12($s1)'), b.replace('0xbf00', '0xbe80').replace('8($s1)', '12($s1)')) for m, a, b in CLAMP_ROWS]
EDITS = [
    ("0.5f", "0.25f"), ("0.5f", "0.5F"), ("0.5f", "1e"), ("0.5f", "340282356779733661637539395458142568448.0f"), ("record) + 8", "record) + 16"), ("report();", "report(bound);"),
    ("report();", "report(&upper);"), ("report();", "report(&lower);"), ("0.0002f", "0.0003f"), ("f32 bound;", "float bound;"), ("f32 bound;", "int bound;"), ("f32 current;", "volatile f32 current;"),
    ("int upper;", "u32 upper;"), ("int upper;", "s32 upper;"), ("int upper;", "volatile int upper;"), ("    int upper;", "    int upper;\n    int upper;"), ("{\n    f32", "{\n    int q;\n    f32"),
    ("bound = -0.5f;", "bound = -0.5f; // c"), ("    upper = 1;", "    bound = 1.0f;\n    upper = 1;"), ("upper = 0;", "upper = 2;"), ("!= 0", "== 0"), ("(lower ^ 1) | (upper ^ 1)", "(upper ^ 1) | (lower ^ 1)"),
    ("lower = 1;", "    lower = 1;"), ("current = *", "current=*"), ("(-0.5f)", "(-0.25f)"), ("    int lower;", "    f32 lower;"), ("void adjust", "typedef volatile f32 f32;\nvoid adjust"),
    ("    upper = 1;", "    #define x 1\n    upper = 1;"), ("report();", "report(upper);"), ("0.5f, current", "0.5F, current"),
]
HEADERS = ["", "", "", "", "typedef volatile s32 g;", "#define upper u", "#define bound b", "extern volatile f32 other;"]
CROW_EDITS = [
    lambda r: r[1:], lambda r: r[:-1], lambda r: r + CLAMP_ROWS_2, lambda r: [(k, a.replace("0xbf00", "0x3f00"), b.replace("0xbf00", "0x3f00")) for k, a, b in r],
    lambda r: [(k, a.replace("8($s1)", "12($s1)"), b) for k, a, b in r], lambda r: [(k, a, b.replace("8($s1)", "12($s1)")) for k, a, b in r],
    lambda r: [(k, a, b.replace("$f2", "$f4")) for k, a, b in r], lambda r: [(k, a.replace("bc1tl", "bc1t"), b) for k, a, b in r], lambda r: [(k, a, "") for k, a, b in r[4:5]] + [x for x in r if x[0] != 'o'],
    lambda r: [("o", LOAD, "")] + r[1:], lambda r: [(k, a, b) for k, a, b in r if a != "nop"], lambda r: r[:3] + [(" ", "nop", "nop")] + r[3:], lambda r: r + r,
    lambda r: [(k, a.replace("ori $at, $at, 0", "ori $at, $at, 0x"), b) for k, a, b in r], lambda r: [(k, a.replace("0xbf00", "0xzz"), b) for k, a, b in r],
]
PROW_EDITS = [
    lambda r: r[:24], lambda r: r[1:24], lambda r: r[:20], lambda r: [(k, a.replace("0xb951", "0xb952"), b) for k, a, b in r], lambda r: [(k, a.replace("0x3951", "0x3952"), b) for k, a, b in r],
    lambda r: [(k, a.replace("bc1t .Lsecond", "bc1f .Lsecond"), b) for k, a, b in r], lambda r: [(k, a, b.replace("or $v0, $v0, $v1", "nop")) for k, a, b in r],
    lambda r: [(k, a.replace("xori $v1, $v1, 1", "xori $v1, $v1, 0"), b) for k, a, b in r], lambda r: [(" ", "nop", "nop")] * 30 + r, lambda r: [(" ", "nop", "nop")] * 3 + r,
    lambda r: r + r, lambda r: [(k, a.replace("mtc1 $at, $f0", "mtc1 $at, $f2"), b) for k, a, b in r], lambda r: [(k, a.replace("jal next_value", "nop"), b) for k, a, b in r],
]


def args(rng):
    two = rng.random() < .3
    src = common.mutate(rng, TWO_SOURCE if two else SOURCE, EDITS, rounds=(0, 0, 0, 1, 1, 2))
    if rng.random() < .02:
        src = src.replace("}", "", 1)
    rows = [tuple(r) for r in CLAMP_ROWS] + ([tuple(r) for r in CLAMP_ROWS_2] if two else []) + [tuple(r) for r in PREDICATE_ROWS[:24]]
    for _ in range(rng.choice((0, 0, 0, 1, 1, 2))):
        try:
            rows = [tuple(r) for r in rng.choice(CROW_EDITS if rng.random() < .5 else PROW_EDITS)(rows)]
        except (IndexError, ValueError):
            pass
    budget = rng.choice([None] * 5 + [1, 5, 200, 300, 400, 500, 600, 700])
    return [src, "adjust" if rng.random() < .95 else "g", [list(r) for r in rows], rng.choice(HEADERS), budget]


# ---- split_register_variants: a clamp whose lower bound sits in the register the loaded value needs
SPLIT_SOURCE = '''
void adjust(char *record)
{
    f32 value;
    f32 bound;
    bound = 0.25f;
    value = *((f32 *) (((char *) record) + 8));
    if ((value < 0.25f) || ((bound = 0.5f, value > 0.5f))) {
        *((f32 *) (((char *) record) + 8)) = bound;
    }
}
'''


def swapped_rows(offset="8($s1)", low="0x3e80", high="0x3f00", value="$f0", bound="$f2"):
    left = [
        f'lui $at, {low}', 'ori $at, $at, 0', f'mtc1 $at, {bound}', f'lwc1 {value}, {offset}', f'c.lt.s {value}, {bound}', 'nop', 'nop', 'bc1tl .Lx', f'swc1 {bound}, {offset}',
        f'lui $at, {high}', 'ori $at, $at, 0', f'mtc1 $at, {bound}', 'nop', f'c.lt.s {bound}, {value}', 'nop', 'nop', 'bc1f .Ly', 'nop', f'swc1 {bound}, {offset}',
    ]
    left[11] = left[2]
    right = list(left)
    right[2:5] = [f'mtc1 $at, {value}', f'lwc1 {bound}, {offset}', f'c.lt.s {bound}, {value}']
    right[8] = right[18] = f'swc1 {value}, {offset}'
    right[11] = right[2]
    right[13] = f'c.lt.s {value}, {bound}'
    return [(' ' if a == b else 'r', a, b) for a, b in zip(left, right)]


SPLIT_EDITS = [
    ("0.5f", "0.25f"), ("0.25f", "0.5f"), ("0.5f", "0.5F"), ("0.5f", "1e"), ("record) + 8", "record) + 12"), ("f32 bound;", "int bound;"), ("f32 value;", "float value;"),
    ("f32 value;", "volatile f32 value;"), ("    bound = 0.25f;", "    bound = 0.25f; // c"), ("    value =", "    use(&bound);\n    value ="), ("*((f32 *) (((char *) record) + 8)) = bound;", "*((f32 *) (((char *) record) + 8)) = bound; bound = 1.0f;"),
    ("void adjust", "typedef volatile f32 f32;\nvoid adjust"), ("void adjust", "#define value v\nvoid adjust"), ("value > 0.5f", "value > 0.75f"), ("    bound = 0.25f;\n", "    x = 1;\n    bound = 0.25f;\n"),
]
SROW_EDITS = [
    lambda r: r[1:], lambda r: r[:-1], lambda r: swapped_rows("12($s1)"), lambda r: swapped_rows(low="0x3e00"), lambda r: swapped_rows(high="0x3e80"), lambda r: swapped_rows(value="$f4"),
    lambda r: swapped_rows(bound="$f4"), lambda r: [(k, a, b) for k, a, b in r if a != "nop"], lambda r: [(" ", a, a) for _, a, _ in r], lambda r: r + r,
    lambda r: [(k, a.replace("bc1tl", "bc1t"), b) for k, a, b in r], lambda r: [(k, a, b.replace("c.lt.s $f2, $f0", "c.lt.s $f0, $f2")) for k, a, b in r],
]


def split_args(rng):
    src = common.mutate(rng, SPLIT_SOURCE, SPLIT_EDITS, rounds=(0, 0, 0, 1, 1, 2))
    rows = [tuple(r) for r in swapped_rows()]
    for _ in range(rng.choice((0, 0, 0, 1, 1))):
        try:
            rows = [tuple(r) for r in rng.choice(SROW_EDITS)(rows)]
        except (IndexError, ValueError):
            pass
    return [src, "adjust" if rng.random() < .95 else "g", [list(r) for r in rows], rng.choice(HEADERS)]


FUNCTIONS = {"balanced_clamp_predicates.variants": args, "balanced_clamp_predicates.split_register_variants": split_args}
WRAPPERS = {
    "balanced_clamp_predicates.variants": lambda s, n, r, h, m: variants(s, n, r, header=h, max_bytes=m),
    "balanced_clamp_predicates.split_register_variants": lambda s, n, r, h: split_register_variants(s, n, r, header=h),
}
