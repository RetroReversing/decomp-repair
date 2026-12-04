"""Generators for projection_argument_before_store: the module test's source and measured rows, mutated and with edited rows."""
from decomprepair.projection_argument_before_store import variants

from . import common

C = common.test_constants("projection_argument_before_store")
SOURCE = C["SOURCE"]
HIGH = 'lui $at, %hi(heading)'
LOW = 'lwc1 $f12, %lo(heading)($at)'
STORE = 'swc1 $f2, 4($s2)'
SECOND = 'swc1 $f2, 8($s2)'
CALL = 'jal project_y'
ROWS = [
    (' ', HIGH, HIGH), (' ', 'jal project_x', 'jal project_x'), (' ', LOW, LOW), (' ', 'mul.s $f0, $f0, $f20', 'mul.s $f0, $f0, $f20'),
    (' ', 'add.s $f2, $f2, $f0', 'add.s $f2, $f2, $f0'), ('o', '', STORE), (' ', HIGH, HIGH), ('o', '', CALL), (' ', LOW, LOW),
    ('o', CALL, ''), ('o', STORE, ''), (' ', SECOND, SECOND),
]
SRC_EDITS = [
    ("project_y(heading)", "project_y(other)"), ("project_y(heading)", "project_x(heading)"), ("project_x(heading)", "project_z(heading)"),
    ("extern float heading;", "extern const float heading;"), ("extern float heading;", "extern double heading;"), ("extern float heading;", ""),
    ("output) + 4", "output) + 6"), ("output) + 8", "output) + 4"), ("state) + 12", "other) + 12"), ("0.25f", "0.5f"), ("(float) (", "(f32) ("),
    ("(float *)", "(f32 *)"), ("first_bias", "x"), ("{\n", "{\n    int repair_projection_value;\n"), ("{\n", "{\n    #define heading 2\n"),
    ("project(void", "other(void"), ("0.25f)", "0.25f /* c */)"), ("    *((float *) (((char *) output) + 8))", "    if (a)\n    *((float *) (((char *) output) + 8))"),
    ("{\n    *((float", "{\n    x = 1;\n    *((float"), ("{\n    *((float", "{\n    *((float"), ("state) + 16", "output) + 16"),
]
HEADERS = ["", "", "", "", "", "typedef volatile f32 g;", "#define project_x px", "#define output o", "#include <a.h>"]
ROW_EDITS = [
    lambda r: r[1:], lambda r: r[:-1], lambda r: r[2:], lambda r: r[:3] + r[4:],
    lambda r: [(k, a.replace("$f2", "$f4"), b.replace("$f2", "$f4")) for k, a, b in r], lambda r: [(k, a.replace("heading", "other"), b.replace("heading", "other")) for k, a, b in r],
    lambda r: [(k, a.replace("project_y", "project_x"), b.replace("project_y", "project_x")) for k, a, b in r],
    lambda r: [(k, a.replace("8($s2)", "4($s2)"), b.replace("8($s2)", "4($s2)")) for k, a, b in r],
    lambda r: [(k, a.replace("8($s2)", "10($s2)"), b.replace("8($s2)", "10($s2)")) for k, a, b in r],
    lambda r: [(k, a.replace("($s2)", "($s3)"), b) for k, a, b in r[11:]] and r[:11] + [(k, a.replace("($s2)", "($s3)"), b.replace("($s2)", "($s3)")) for k, a, b in r[11:]],
    lambda r: [(" ", "nop", "nop")] + r, lambda r: [(" ", "nop", "nop")] * 4 + r, lambda r: r[1:] + r[:1], lambda r: r[:7] + r[8:], lambda r: r[:5] + r[6:],
    lambda r: [(k, a, b.replace("jal project_y", "jal other")) for k, a, b in r], lambda r: [(k, a.replace("$f12", "$f14"), b) for k, a, b in r],
    lambda r: [(k, a.replace("4($s2)", "0x4($s2)"), b.replace("4($s2)", "0x4($s2)")) for k, a, b in r],
    lambda r: [(k, a.replace("4($s2)", "0x99999999999999999999999999999999999999999($s2)"), b.replace("4($s2)", "0x99999999999999999999999999999999999999999($s2)")) for k, a, b in r],
    lambda r: r[:5] + [r[6], r[5]] + r[7:],
]


def args(rng):
    src = common.mutate(rng, SOURCE, SRC_EDITS)
    rows = [tuple(r) for r in ROWS]
    for _ in range(rng.choice([0, 0, 0, 0, 1, 1, 2])):
        rows = rng.choice(ROW_EDITS)(rows)
    if rng.random() < .4:
        pre = [(" ", "nop", "nop")] * rng.randint(0, 3)
        rows = pre + [(" ", HIGH, HIGH), (" ", "jal project_x", "jal project_x"), (" ", LOW, LOW)] + rows[3:] if False else rows
    return [src, rng.choice(["project"] * 14 + ["nope"]), [list(r) for r in rows], rng.choice(HEADERS)]


def run(source, name, rows, header):
    return variants(source, name, [tuple(r) for r in rows], header=header)


FUNCTIONS = {"projection_argument_before_store.variants": args}
WRAPPERS = {"projection_argument_before_store.variants": run}
