"""Generators for rejected_branch_default: the module test's mode-default source and its measured rows, mutated (the default values,
arm shapes, escapes, macros, declarations) with edited rows (offsets, markers, missing branches)."""
from decomprepair.rejected_branch_default import variants

from . import common

C = common.test_constants("rejected_branch_default")
SOURCE = C["SOURCE"]
ROWS = [
    (" ", "bc1f .Ltested", "bc1f .Ltested"),
    (" ", "addiu $s0, $zero, 1", "addiu $s0, $zero, 1"),
    (" ", "and $v0, $v0, $v1", "and $v0, $v0, $v1"),
    ("i", "bnez $v0, .Ldone", "bnez $v0, .Lprior"),
    ("o", "addiu $s0, $zero, 1", "nop"),
    (" ", "and $v0, $v0, $v1", "and $v0, $v0, $v1"),
    ("i", "bnez $v0, .Ldone", "bnez $v0, .Lprior"),
    ("<", "addiu $s0, $zero, 1", ""),
]
EDITS = [
    ("            var_s0 = 1;\n            if (final)", "            if (final)"), ("value = 0.0f;", "value = var_s0;"), ("            observe();", "            if (final) return;"),
    ("var_s0 = 1;", "var_s0 = 0x1;"), ("var_s0", "var_s0_2"), ("var_s0", "var_s1"), ("s32 var_s0;", "int var_s0;"), ("s32 var_s0;", "u32 var_s0;"),
    ("if (!(low & high))", "if (low & high)"), ("if (!(low & high))", "if (!(low && high))"), ("if (!(low & high))", "if ( ! ( low  &  high ) )"),
    ("        var_s0 = 1;\n        if", "        var_s0 = 1;\n        var_s0 = 1;\n        if"), ("else\n    {", "else if (a)\n    {"), ("    else\n    {\n        observe();", "    else\n        observe();"),
    ("var_s0 = 2;", "var_s0 = 2; goto out;"), ("    use(var_s0);", "    use(var_s0);\nout:"), ("store(value);", "store(&var_s0);"), ("f32 value;", "f32 value; s32 other;"),
    ("    var_s0 = 1;\n    if", "    /* c */\n    var_s0 = 1;\n    if"), ("    var_s0 = 1;\n    if", "    var_s0 = 1; \n    if"), ("{\n    s32 var_s0;", "{\n    s32 var_s0;\n    x = 1;"),
    ("        var_s0 = 1;\n        if", "        var_s0 = 1;\n        case 1:\n        if"), ("0.1f", "0.1f && q"), ("var_s0 = 1;\n    if", "var_s0 = 1;\n    while (a) {}\n    if"),
    ("classify", "g"), ("if (final)\n            {", "if (final)\n            {\n                var_s0 = 1;"), ("            var_s0 = 1;", "            var_s0 = 1; // x"),
    ("s32 var_s0;", "s32 var_s0, y;"), ("s32 final)", "s32 final, s32 var_s0)"), ("var_s0 = 1;\n    if", "var_s0 = 0;\n    if"),
]
ROW_EDITS = [
    lambda r: r[:-1], lambda r: [(k, a.replace("$s0", "$s1"), b) for k, a, b in r], lambda r: [(k, a.replace("zero, 1", "zero, 2"), b) for k, a, b in r],
    lambda r: [(" ", a, a) for _, a, _ in r], lambda r: [(k, a.replace("bc1f", "bc1t"), b) for k, a, b in r], lambda r: [(k, a.replace("bnez", "bnel"), b) for k, a, b in r],
    lambda r: r[:3] + [(k, a, b) for k, a, b in r[3:]] + [(" ", "nop", "nop")] * 30 + r[3:], lambda r: r[:4] + [(" ", "nop", "nop")] * 25 + r[4:],
    lambda r: r[:4] + [(" ", "nop", "nop")] * 2 + r[4:], lambda r: [(k, a.replace("zero, 1", "zero, 0x1"), b) for k, a, b in r], lambda r: [(k, a.replace("zero, 1", "zero, 01"), b) for k, a, b in r],
    lambda r: [(k, a, b) for k, a, b in r if k != "<"], lambda r: [(" ", a, b) if k in "io" else (k, a, b) for k, a, b in r], lambda r: [r[0]] + r[2:],
    lambda r: [(k, a.replace(".Ldone", ""), b) for k, a, b in r], lambda r: [("i", a, b) if k == "<" else (k, a, b) for k, a, b in r],
    lambda r: r + [("i", "bnez $v0, .L", "x"), ("i", "addiu $s0, $zero, 1", "")], lambda r: [(k, "" if k == "<" else a, b) for k, a, b in r],
]
HEADERS = ["", "", "", "", "typedef volatile int s32;", "#define s32 int", "#define low 1", "#undef high", "#define var_s0 v", "typedef s32 t;", "#define final 0", "volatile s32 z;"]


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
    return [src, "classify" if rng.random() < .97 else "g", [list(r) for r in rows], rng.choice(HEADERS)]


FUNCTIONS = {"rejected_branch_default.variants": args}
WRAPPERS = {"rejected_branch_default.variants": lambda s, n, r, h: variants(s, n, r, header=h)}
