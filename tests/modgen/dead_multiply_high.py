"""Generators for dead_multiply_high (tests/module_diff.py): the drafts of tests/test_dead_multiply_high.py with mutations."""
from .common import mutate, test_constants

_C = test_constants("dead_multiply_high")
DRAFT, CALLEES = _C["DRAFT"], _C["CALLEES"]
EDITS = [
    ("play(0x84, temp_hi)", "play(0x84)"), ("play(0x84, temp_hi)", "play(0x84, temp_hi, 3)"), ("MULT_HI(", "MULTU_HI("), ("MULT_HI(", "(s32) MULT_HI("),
    ("MULT_HI(", "DMULT_HI("), ("(p[0] - p[1]), 0x", "next(), 0x"), ("(p[0] - p[1]), 0x", "p[0]++, 0x"), ("temp_hi = MULT", "temp_hi += MULT"),
    ("    s32 temp_hi;", "    s32 temp_hi;\n    s32 other;"), ("    p[2]", "    temp_hi = MULT_HI(p[1], 0x1);\n    p[2]"),
    ("    p[2]", "    other = p[0] == 1;\n    p[2]"), ("s32 temp_hi;", "s32 temp_hi, other;"), ("MULT_HI((p[0] - p[1]), 0x66666667)", "MULT_HI(sizeof(p), 3)"),
    ("MULT_HI((p[0] - p[1]), 0x66666667)", "MULT_HI(M2C_FIELD(p, s32, 4), 3)"), ("void f(", "void g(s32 x);\nvoid f("), ("temp_hi = ", "temp_hi = 1; temp_hi = "),
    ("    temp_hi = MULT_HI", "    {temp_hi = MULT_HI"), ("0x66666667);", "0x66666667); // c"), ("{\n", "{\n#if 1\n"),
]
CALLEE_EDITS = [("s16 arg0", "s16 arg0, s32 b"), ("s16 arg0", "void"), ("s32 play", "void play"), ("play(", "stop(")]


def args(rng):
    src = mutate(rng, DRAFT, EDITS, rounds=(0, 1, 1, 2, 2, 3))
    callees = mutate(rng, CALLEES, CALLEE_EDITS, rounds=(0, 0, 1)) if rng.random() < .85 else ""
    return [src, "f" if rng.random() < .96 else "h", callees]


FUNCTIONS = {"dead_multiply_high.variants": args}
