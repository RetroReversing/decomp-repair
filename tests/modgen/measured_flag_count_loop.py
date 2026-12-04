"""Generators for measured_flag_count_loop (tests/module_diff.py): tests/test_measured_flag_count_loop.py's source, rows and symbol table with
mutations on each guard. `resolve` is a dict of symbol -> address (WRAPPERS passes its `.get`)."""
from decomprepair.measured_flag_count_loop import variants as _variants

from .common import mutate

HEADER = 'typedef signed int s32; typedef unsigned short u16; typedef signed char s8;'
SOURCE = '''#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))
extern int owner;
extern int state;
s32 count_flags(s32 flags) {
    s32 hits;
    s32 index;
    void *cursor;
    index = 0;
    cursor = M2C_FIELD(&owner, void **, 32);
    hits = 0;
    if (M2C_FIELD(&state, s32 *, 16) > 0) {
        do {
            if (M2C_FIELD(cursor, s32 *, 0) != 0) {
                if (M2C_FIELD(cursor, u16 *, 6) != 0) {
                    if (!(flags & 1)) { index += 1; }
                    else { goto hit; }
                } else {
                    if (flags & 2) { hit: hits += 1; }
                    goto next;
                }
            } else { next: index += 1; }
            cursor += 12;
        } while (index < M2C_FIELD(&state, s32 *, 16));
    }
    return hits;
}
'''
OPS = ['lui $v0, %hi(count)', 'lw $v0, %lo(count)($v0)', 'blez $v0, 0x70', 'lhu $v0, 6($v1)', 'addiu $v1, $v1, 12']
SRC_EDITS = [("index += 1;", "side(); index += 1;"), ("s32 count_flags(s32 flags)", "s32 count_flags(\ns32 flags)"), ("cursor += 12;", "cursor += 0xc;"), ("u16 *, 6", "u16 *, 0x6"),
             ("flags & 1", "flags & 0"), ("flags & 2", "flags & 70000"), ("cursor", "hits"), ("hit:", "hit2:"), ("goto next;", "goto hit;"), ("count_flags", "other"), ("s32 *, 16) > 0", "s32 *, 16) > 1"),
             ("void *cursor;", "void *cursor; /* c */"), ("&owner", "&state"), ("s32 *, 0)", "s32 *, 40000)"), ("cursor += 12", "cursor += 0")]
HEAD_EDITS = [("$", "\nextern float count;"), ("$", "\n#define hits external_hits"), ("unsigned short", "volatile unsigned short"), ("signed char", "char"), ("$", "\n#define __repair_zero 0"),
              ("signed int", "int"), ("$", "\nextern int count;")]


def args(rng):
    src = mutate(rng, SOURCE, SRC_EDITS, rounds=(0, 0, 0, 0, 1, 1, 2))
    header = HEADER
    for _ in range(rng.choice([0, 0, 0, 0, 1])):
        old, new = rng.choice(HEAD_EDITS)
        header = header + new if old == "$" else header.replace(old, new, 1)
    ops = list(OPS)
    for _ in range(rng.choice([0, 0, 0, 0, 1])):
        k = rng.randrange(len(ops))
        ops[k] = rng.choice([ops[k].replace("6", "7"), ops[k].replace("12", "0xc"), "nop", ops[k].replace("count", "total"), ops[k].replace("$v0", "$a0")])
    if rng.random() < .1:
        ops.pop(rng.randrange(len(ops)))
    rows = [("r", op, "") if rng.random() < .93 else ("r", "", op) for op in ops]
    table = {"state": 0x1000, "count": 0x1010}
    if rng.random() < .1:
        table["count"] += rng.choice([4, -4])
    if rng.random() < .04:
        table.pop(rng.choice(["state", "count"]))
    resolve = table if rng.random() < .94 else None
    return [src, rng.choice(["count_flags"] * 9 + ["nope"]), header, rows, resolve]


def _run(source, name, header, rows, resolve):
    return _variants(source, name, header, rows, None if resolve is None else resolve.get)


FUNCTIONS = {"measured_flag_count_loop.variants": args}
WRAPPERS = {"measured_flag_count_loop.variants": _run}
