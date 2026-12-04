"""Generators for measured_teardown_pointer_order (tests/module_diff.py): tests/test_measured_teardown_pointer_order.py's source, paired rows, flags
and symbol table with mutations on each guard. `resolve` is a dict of symbol -> address (WRAPPERS passes its `.get`)."""
from decomprepair.measured_teardown_pointer_order import variants as _variants

from .common import mutate

HEADER = 'typedef signed char s8; typedef signed short s16; typedef signed int s32;'
SOURCE = '''typedef s32 M2C_UNK;
#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))
extern void *selection;
extern s8 phase;
extern M2C_UNK state;
extern M2C_UNK cb_one;
extern M2C_UNK cb_two;
s32 f(s32 first_arg, M2C_UNK second_arg) {
    prepare();
    reset(first_arg, second_arg);
    phase = 2;
    M2C_FIELD(selection, M2C_UNK **, 8) = &cb_one;
    M2C_FIELD(selection, M2C_UNK **, 12) = &cb_two;
    M2C_FIELD(M2C_FIELD(&state, void **, 32), s16 *, 4) = 0;
    teardown(M2C_FIELD(&state, void **, 32));
    finish();
    return 1;
}
'''
OPS = ['jal prepare', 'jal reset', 'lui $v1, %hi(selection)', 'lw $v1, %lo(selection)($v1)', 'lui $a0, %hi(records)', 'lw $a0, %lo(records)($a0)', 'addiu $v0, $zero, 2',
       'lui $at, %hi(phase)', 'sb $v0, %lo(phase)($at)', 'lui $v0, %hi(cb_one)', 'addiu $v0, $v0, %lo(cb_one)', 'sw $v0, 8($v1)', 'lui $v0, %hi(cb_two)',
       'addiu $v0, $v0, %lo(cb_two)', 'sw $v0, 12($v1)', 'jal teardown', 'sh $zero, 4($a0)', 'jal finish', 'nop']
CAND = OPS[:4] + OPS[6:15] + OPS[4:6] + OPS[15:]
SRC_EDITS = [("finish();", "finish(); extra();"), ("extern void *selection;", "extern volatile void *selection;"), ("phase = 2;", "phase = 0x2;"), ("8) = &cb_one", "10) = &cb_one"),
             ("12) = &cb_two", "9) = &cb_two"), ("s16 *, 4", "s16 *, 0x4"), ("prepare", "reset"), ("extern s8 phase;", "extern s32 phase;"), ("typedef s32 M2C_UNK;", "typedef int M2C_UNK;"),
             ("M2C_UNK second_arg", "s32 second_arg"), ("return 1;", "return 2;"), ("selection", "state"), ("/* c */", ""), ("prepare();", "/* c */ prepare();")]
HEAD_EDITS = [("signed short", "volatile short"), ("$", "\n#define selection hidden"), ("signed char", "char"), ("$", "\n#define __repair_list 1"), ("signed int", "int")]


def args(rng):
    src = mutate(rng, SOURCE, SRC_EDITS, rounds=(0, 0, 0, 0, 1, 1, 2))
    header = HEADER
    for _ in range(rng.choice([0, 0, 0, 0, 1])):
        old, new = rng.choice(HEAD_EDITS)
        header = header + new if old == "$" else header.replace(old, new, 1)
    ops, cand = list(OPS), list(CAND)
    for _ in range(rng.choice([0, 0, 0, 0, 1, 2])):
        k = rng.randrange(len(ops))
        ops[k] = rng.choice([ops[k].replace("2", "3"), ops[k].replace("12", "0xc"), "nop", ops[k].replace("records", "recs"), ops[k].replace("$a0", "$a1")])
    if rng.random() < .1:
        cand = list(OPS)
    if rng.random() < .08:
        ops, cand = ops[:-2], cand[:-2]
    rows = [("o", a, b) for a, b in zip(ops, cand)]
    flags = rng.choice([["-mgp32"], ["-mgp32"], ["-mabi=32"], ["-mgp32", "-mabi=64"], ["-mabi=64"], [], None, ["-O2"], ["-mgp32", "-m64"]])
    table = {"state": 0x1000, "records": 0x1020}
    if rng.random() < .1:
        table["records"] += rng.choice([4, -4])
    if rng.random() < .04:
        table.pop(rng.choice(["state", "records"]))
    resolve = table if rng.random() < .94 else None
    return [src, rng.choice(["f"] * 9 + ["nope"]), header, rows, flags, resolve]


def _run(source, name, header, rows, flags, resolve):
    return _variants(source, name, header, rows, flags, None if resolve is None else resolve.get)


FUNCTIONS = {"measured_teardown_pointer_order.variants": args}
WRAPPERS = {"measured_teardown_pointer_order.variants": _run}
