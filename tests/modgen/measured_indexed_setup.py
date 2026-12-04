"""Generators for measured_indexed_setup (tests/module_diff.py): tests/test_measured_indexed_setup.py's source, rows, flags and symbol table
with random offsets and mutations on each guard. `resolve` is a dict of symbol -> address (WRAPPERS passes its `.get`)."""
from decomprepair.measured_indexed_setup import variants as _variants

from .common import mutate

HEADER = 'typedef signed int s32; typedef signed char s8; typedef signed short s16; typedef unsigned char u8;'
SOURCE = '''typedef s32 M2C_UNK;
#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))
extern M2C_UNK state;
extern void *current;
extern M2C_UNK callback1, callback2;
s32 setup(s32 a, M2C_UNK b) {
    if (M2C_FIELD(M2C_FIELD(&state, void **, 4), s16 *, 2) == 5) {
        read_item(M2C_FIELD((M2C_FIELD(&state, s32 *, 16) + M2C_FIELD(current, s8 *, 8)), u8 *, 12));
        finish();
    }
    reset(a, b);
    M2C_FIELD(current, s8 *, 20) = 0;
    M2C_FIELD(current, M2C_UNK **, 24) = &callback1;
    M2C_FIELD(current, M2C_UNK **, 28) = &callback2;
    M2C_FIELD(current, s8 *, 32) = 0;
    return 0;
}
'''
OPS = ['lui $v1, %hi(table)', 'lw $v1, %lo(table)($v1)', 'lb $v0, 8($v0)', 'addu $v1, $v1, $v0', 'jal read_item', 'lbu $a0, 12($v1)',
       'lui $a0, %hi(current)', 'lw $a0, %lo(current)($a0)', 'sb $zero, 20($a0)', 'lui $a1, %hi(current)', 'lw $a1, %lo(current)($a1)',
       'sw $v1, 24($a0)', 'sw $v1, 28($a0)', 'sb $zero, 32($a1)']
SRC_EDITS = [("finish();", "finish(); other();"), ("reset(a, b);", "/* keep */ reset(a, b);"), ("extern void *current;", "extern volatile void *current;"), ("== 5", "== 0x5"),
             ("s16 *, 2", "s16 *, 0x2"), ("setup(s32 a, M2C_UNK b)", "setup(s32 b, M2C_UNK a)"), ("callback2", "callback1"), ("&callback1", "&callback2"), ("s8 *, 8", "s8 *, 40000"),
             ("current", "state"), ("reset", "finish"), ("typedef s32 M2C_UNK;", "typedef int M2C_UNK;"), ("#define M2C_FIELD(expr, type_ptr, offset)", "#undef M2C_FIELD\n#define M2C_FIELD(expr, type_ptr, offset)"),
             ("s8 *, 20", "s8 *, 21"), ("return 0;", "return 1;"), ("extern void *current;", "extern int current;"), ("u8 *, 12", "u8 *, 8")]
HEAD_EDITS = [("signed int", "volatile int"), ("typedef unsigned char u8;", ""), ("signed char", "char"), ("$", "\n#define read_item(x) another(x)"), ("$", "\n#define __repair_first 1"),
              ("signed short", "short int"), ("$", " int __repair_last;")]


def args(rng):
    src = mutate(rng, SOURCE, SRC_EDITS, rounds=(0, 0, 0, 0, 1, 1, 2))
    header = HEADER
    for _ in range(rng.choice([0, 0, 0, 0, 1])):
        old, new = rng.choice(HEAD_EDITS)
        header = header + new if old == "$" else header.replace(old, new, 1)
    ops = list(OPS)
    for _ in range(rng.choice([0, 0, 0, 0, 1, 2])):
        k = rng.randrange(len(ops))
        ops[k] = rng.choice([ops[k].replace("8", "9"), ops[k].replace("12", "0xc"), "nop", ops[k].replace("table", "tab"), ops[k].replace("$v1", "$v0")])
    if rng.random() < .08:
        ops = ops[:rng.randint(0, len(ops))]
    rows = [("r", op, "") if rng.random() < .93 else ("r", "", op) for op in ops]
    flags = rng.choice([["-mgp32"], ["-mgp32"], ["-mabi=32"], ["-mgp32", "-mabi=64"], ["-mabi=64"], [], None, ["-O2"], ["-mgp32", "-mabi=eabi"]])
    table = {"state": 0x1000, "table": 0x1010}
    if rng.random() < .1:
        table["table"] += rng.choice([4, -4])
    if rng.random() < .04:
        table.pop(rng.choice(["state", "table"]))
    resolve = table if rng.random() < .94 else None
    return [src, rng.choice(["setup"] * 9 + ["nope"]), header, rows, flags, resolve]


def _run(source, name, header, rows, flags, resolve):
    return _variants(source, name, header, rows, flags, None if resolve is None else resolve.get)


FUNCTIONS = {"measured_indexed_setup.variants": args}
WRAPPERS = {"measured_indexed_setup.variants": _run}
