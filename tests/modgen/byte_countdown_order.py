"""Generators for byte_countdown_order (tests/module_diff.py): the module's own source and measured rows, mutated."""
from decomprepair.byte_countdown_order import variants

from . import common

SOURCE = """\
static inline s8 read_byte(char *pointer, int offset)
{
    return *((s8 *) (pointer + offset));
}
int update(char *record)
{
    s32 value;
    value = read_byte((char *) record, 12);
    *((u8 *) (((char *) record) + 4)) = (u8) ((*((u8 *) (((char *) record) + 4))) - 1);
    if (value < read_byte((char *) record, 16))
        return value;
    return 0;
}
"""
ROWS = [
    ['>', '', 'lb $v0, 12($s1)'],
    ['r', 'lbu $v0, 4($s1)', 'lbu $v1, 4($s1)'],
    ['<', 'lb $v1, 12($s1)', ''],
    [' ', 'lb $a0, 16($s1)', 'lb $a0, 16($s1)'],
    ['r', 'addiu $v0, $v0, -1', 'addiu $v1, $v1, -1'],
    ['r', 'sb $v0, 4($s1)', 'sb $v1, 4($s1)'],
]
SRC_EDITS = [(", 16)", ", 17)"), ("(pointer + offset)", "(pointer + offset + 1)"), ("update", "other"), ("value = read", "value = other"),
             ("char *record)", "volatile char *record)"), ("s32 value;", "s32 value; /* c */"), ("12)", "0xc)"), ("+ 4)", "+ 0x4)"),
             ("static inline s8", "inline static s8"), ("record", "value"), ("- 1)", "- 2)"), ("(u8) (", "(u8)("), ("s8 read_byte", "s16 read_byte")]
ROW_EDITS = [("12(", "13("), ("-1", "0xffff"), ("-1", "-2"), ("$s1", "$s2"), ("lbu $v1", "lbu $v0"), ("4($s1)", "0x4($s1)"), ("lb $v1, 12", "lb $v0, 12")]


def args(rng):
    src = common.mutate(rng, SOURCE, SRC_EDITS)
    rows = []
    for r in ROWS:
        r = [common.mutate(rng, x, ROW_EDITS, rounds=(0, 0, 0, 0, 1)) if x else x for x in r]
        rows.append(r)
    if rng.random() < .1:
        rng.shuffle(rows)
    if rng.random() < .1:
        rows = [[" ", r[1], r[1]] for r in rows if r[1]]
    if rng.random() < .05:
        rows = rows[:rng.randint(0, len(rows))]
    header = rng.choice([""] * 8 + ["typedef volatile unsigned char u8;", "#define read_byte other_reader", "u32 repair_countdown_byte;", "#include <x.h>"])
    return [src, rng.choice(["update"] * 9 + ["nope"]), rows, header]


def run(source, name, rows, header):
    return variants(source, name, [tuple(r) for r in rows], header=header)


FUNCTIONS = {"byte_countdown_order.variants": args}
WRAPPERS = {"byte_countdown_order.variants": run}
