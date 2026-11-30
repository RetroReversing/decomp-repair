"""Generators for halfword_before_float_store (tests/module_diff.py): the module's own source and measured rows, mutated."""
from decomprepair.halfword_before_float_store import variants

from . import common

SOURCE = """
extern f32 scale;
int adjust(void *actor)
{
    scale = 0.6f;
    if ((*((s16 *) (((char *) (*((void **) (((char *) actor) + 20)))) + 16))) < 7)
        return 1;
    return 0;
}
"""
ROWS = [
    ['o', 'lw $v0, 20($s1)', ''],
    [' ', 'lui $at, 0x3f19', 'lui $at, 0x3f19'],
    [' ', 'ori $at, $at, 0x999a', 'ori $at, $at, 0x999a'],
    [' ', 'mtc1 $at, $f0', 'mtc1 $at, $f0'],
    ['o', 'lh $v0, 16($v0)', ''],
    [' ', 'lui $at, %hi(scale)', 'lui $at, %hi(scale)'],
    [' ', 'swc1 $f0, %lo(scale)($at)', 'swc1 $f0, %lo(scale)($at)'],
    ['o', '', 'lw $v0, 20($s1)'],
    ['o', '', 'lh $v0, 16($v0)'],
    [' ', 'slti $v0, $v0, 7', 'slti $v0, $v0, 7'],
]
SRC_EDITS = [("0.6f", "0.7f"), ("+ 20", "+ 21"), ("< 7", "< 6"), ("extern f32", "extern volatile f32"), ("adjust", "other"), ("scale = 0.6f;", "scale = 0.6f; /* c */"),
             ("(s16 *)", "(s16*)"), ("+ 16", "+ 0x10"), ("< 7", "<7"), ("0.6f", "0.6F"), ("0.6f", "1e39"), ("0.6f", "0.60000f"), ("0.6f", "99999999999999999999999999999999999999999.5f"),
             ("actor", "scale"), ("void *actor", "void *actor, s32 repair_signed_field"), ("{\n    scale", "{\n    f32 scale;\n    scale"), ("< 7)", "< 0x7)"),
             ("scale = 0.6f;\n", "scale = 0.6f;\n    scale = 0.6f;\n    if (1 < 7) return 2;\n")]
ROW_EDITS = [("0x3f19", "0x3f1a"), ("0x999a", "0x999b"), ("20(", "21("), ("16(", "17("), ("$f0", "$f2"), ("$v0, $v0, 7", "$v0, $v0, 6"), ("$at, %hi", "$a0, %hi"),
             ("lh $v0, 16($v0)", "lh $v0, 16($v1)"), ("0x3f19", "16153"), ("slti $v0, $v0, 7", "slti $v0, $v0, 0x7"), ("%hi(scale)", "%hi(other)")]


def args(rng):
    src = common.mutate(rng, SOURCE, SRC_EDITS)
    rows = [[common.mutate(rng, x, ROW_EDITS, rounds=(0, 0, 0, 0, 1)) if x else x for x in r] for r in ROWS]
    if rng.random() < .08:
        rows = [[" ", r[1], r[1]] for r in rows if r[1]]
    if rng.random() < .08:
        rng.shuffle(rows)
    if rng.random() < .05:
        rows = rows[:rng.randint(0, len(rows))]
    if rng.random() < .05:
        rows = [[rng.choice("o r"), r[1], r[2]] for r in rows]
    header = rng.choice([""] * 8 + ["typedef volatile short s16;", "typedef volatile float f32;", "#define f32 float", "s32 repair_signed_field;", "#include <x.h>"])
    return [src, rng.choice(["adjust"] * 9 + ["nope"]), rows, header]


def run(source, name, rows, header):
    return variants(source, name, [tuple(r) for r in rows], header=header)


FUNCTIONS = {"halfword_before_float_store.variants": args}
WRAPPERS = {"halfword_before_float_store.variants": run}
