"""Generators for epsilon_predicate_order: the module test's tolerance-pair source (plain and staged forms) with spimdisasm-style target
assembly and staged diff rows, mutated (epsilon, flags, declarations, escapes, ordering) and with edited rows."""
from decomprepair import epsilon_predicate_order as repair

from . import common

C = common.test_constants("epsilon_predicate_order")
SOURCE = C["SOURCE"]
STAGED_SOURCE = SOURCE.replace(
    '    int var_v0_4;', '    int var_v0_4;\n    int held;',
).replace(
    '    var_v0_4 = 1;', '    held = var_v1_3 ^ 1;\n    var_v0_4 = 1;',
).replace(
    '(var_v1_3 ^ 1) | (var_v0_4 ^ 1)', '(var_v0_4 ^ 1) | held',
)
ROWS = [
    'c.le.s $f26, $f22', 'bc1f .L1', 'nop', 'c.le.s $f20, $f26', 'bc1t .L2', 'xori $v1, $v1, 1', 'move $v0, $zero', 'xori $v0, $v0, 1', 'or $v0, $v1, $v0',
]
STAGED_ROWS = [
    'lui $at, 0x3951', 'ori $at, $at, 0xb717', 'mtc1 $at, $f0', 'nop', 'c.le.s $f26, $f0', 'nop', 'nop', 'bc1t .Lfirst', 'addiu $v1, $zero, 1', 'move $v1, $zero',
    'lui $at, 0xb951', 'ori $at, $at, 0xb717', 'mtc1 $at, $f0', 'nop', 'c.le.s $f0, $f26', 'addiu $v0, $zero, 1', 'nop', 'bc1t .Lsecond', 'xori $v1, $v1, 1',
    'move $v0, $zero', 'xori $v0, $v0, 1',
]
STAGED_DIFF = [(' ', op, op) for op in STAGED_ROWS] + [('r', 'or $v0, $v1, $v0', 'or $v0, $v0, $v1')]

SRC_EDITS = [
    ("0.0002f", "0.0003f"), ("(-0.0002f)", "(-0.0003f)"), ("0.0002f", "0.0002F"), ("0.0002f", "1e"), ("0.0002f", "340282356779733661637539395458142568448.0f"),
    ("0.0002f", "9999999999999999999999999999999999999999.0f"), ("var_v1_3 = 0;", "var_v1_3 = 2;"), ("int var_v1_3;", "volatile int var_v1_3;"), ("int var_v1_3;", "u32 var_v1_3;"),
    ("int var_v1_3;", "unsigned int var_v1_3;"), ("int var_v1_3;", "float var_v1_3;"), ("int var_v0_4;", "int var_v0_4, z;"), ("var_v1_3", "var_v1"), ("var_v0_4", "var_v0"),
    ("ready();", "ready(&var_v1_3);"), ("ready();", "ready(&held);"), ("ready();", "ready(& (var_v0_4));"), ("<= 0.0002f", "<=0.0002f"), ("magnitude <=", "other <="),
    ("== 0", "!= 0"), ("== 0", "!= 1"), ("(var_v1_3 ^ 1) | (var_v0_4 ^ 1)", "(var_v0_4 ^ 1) | (var_v1_3 ^ 1)"), ("var_v1_3 = 0;", "var_v1_3 = (unsigned int) 0;"),
    ("int held;", "volatile int held;"), ("int held;", "int var_v1_3;"), ("held | ", "held | "), ("    int var_v0_4;", "    int var_v0_4;\n    int var_v0_4;"),
    ("{\n    int", "{\n    #define held 1\n    int"), ("void f", "typedef volatile s32 s32;\nvoid f"),
]
HEADERS = ["", "", "", "", "typedef volatile s32 g;", "#define held h", "#define var_v1_3 1"]


def asm(rows):
    return '\n'.join(f'/* {index*4:06X} {0x80000000+index*4:08X} 00000000 */ {op}' for index, op in enumerate(rows))


ROW_EDITS = [
    lambda r: r[1:], lambda r: r[:-1], lambda r: r[:-1] + ['or $v0, $v0, $v1'], lambda r: r + r, lambda r: [x for x in r if not x.startswith('c.le.s')],
    lambda r: [x.replace('xori $v1', 'xori $v0') for x in r], lambda r: [x.replace(', 1', ', 0x1') for x in r], lambda r: [x for x in r if 'move' not in x],
    lambda r: r[:3] + r[5:], lambda r: ['nop'] * 40 + r, lambda r: [x.replace('c.le.s', 'c.lt.s') for x in r[:1]] + r[1:], lambda r: r[:6] + ['xori $v1, $v1, 1'] + r[6:],
]
STAGED_EDITS = [
    lambda r: r[:-1], lambda r: r * 2, lambda r: r[:18] + r[19:], lambda r: [(k, a.replace('0x3951', '0x3952'), b) for k, a, b in r],
    lambda r: [(k, a.replace('0xb951', '0xb952'), b) for k, a, b in r], lambda r: [(k, a.replace('0xb951', '0x3951'), b) for k, a, b in r],
    lambda r: [(k, a, b.replace('or $v0, $v0, $v1', 'or $v0, $v1, $v0')) for k, a, b in r], lambda r: [(k, a.replace('$f26, $f0', '$f24, $f0'), b) for k, a, b in r],
    lambda r: [(k, a.replace('c.le.s $f0, $f26', 'c.le.s $f0, $f24'), b) for k, a, b in r], lambda r: [(k, a.replace('move $v0', 'move $v1'), b) for k, a, b in r],
    lambda r: [(k, a, b.replace('move $v0, $zero', 'nop')) for k, a, b in r], lambda r: [(k, a.replace('0xb717', '0xb7'), b) for k, a, b in r],
    lambda r: [(k, a.replace('0xb717', '0xzz'), b) for k, a, b in r[:2]] + r[2:], lambda r: [(" ", "nop", "nop")] * 3 + r,
    lambda r: r[:5] + [(" ", "nop", "nop")] * 4 + r[5:], lambda r: [(k, a, b.replace('xori', 'ori')) for k, a, b in r], lambda r: [("i", "", "nop")] + r,
    lambda r: r + [(k, a, b) for k, a, b in r],
]


def plain_args(rng):
    src = common.mutate(rng, SOURCE, SRC_EDITS, rounds=(0, 0, 0, 1, 1, 2))
    if rng.random() < .02:
        src = src.replace("}", "", 1)
    rows = list(ROWS)
    for _ in range(rng.choice((0, 0, 0, 1, 1))):
        try:
            rows = rng.choice(ROW_EDITS)(rows)
        except (IndexError, ValueError):
            pass
    text = asm(rows)
    if rng.random() < .03:
        text = rng.choice(["", "none"]) if rng.random() < .5 else text.replace("xori", "x0ri")
    return [src, "f" if rng.random() < .95 else "g", text]


def staged_args(rng):
    src = common.mutate(rng, STAGED_SOURCE, SRC_EDITS, rounds=(0, 0, 0, 1, 1, 2))
    if rng.random() < .02:
        src = src.replace("}", "", 1)
    rows = [tuple(r) for r in STAGED_DIFF]
    if rng.random() < .1:
        # two sites sharing an epsilon, one site more than measured, or none
        rows = rows + [tuple(r) for r in STAGED_DIFF]
    for _ in range(rng.choice((0, 0, 0, 1, 1, 2))):
        try:
            rows = [tuple(r) for r in rng.choice(STAGED_EDITS)(rows)]
        except (IndexError, ValueError):
            pass
    return [src, "f" if rng.random() < .95 else "g", [list(r) for r in rows], rng.choice(HEADERS)]


FUNCTIONS = {"epsilon_predicate_order.variants": plain_args, "epsilon_predicate_order.staged_variants": staged_args}
WRAPPERS = {"epsilon_predicate_order.staged_variants": lambda s, n, r, h: repair.staged_variants(s, n, r, header=h)}
