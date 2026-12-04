"""Generators for balanced_reset_copy (tests/module_diff.py): the module's own source and measured rows, mutated."""
from decomprepair import balanced_reset_copy as repair

from . import common

SOURCE = '''
typedef signed char s8;
typedef unsigned char u8;
typedef short s16;

inline static s8 byte_at(char *data, int offset) {
    return *((s8 *) (data + offset));
}

void apply(void *state) {
    struct {
        float vector[3];
        volatile float reserved_word;
    } frame;
    s8 sample;
    s16 saved;
    measure(&frame.vector[0]);
    if (((s8) (*((u8 *) (((char *) state) + 0x19)))) < 0) {
        sample = byte_at((char *) state, 0x36);
        *((u8 *) (((char *) state) + 0x19)) = 0xFU;
        saved = sample;
        sample = (sample < 0x64);
        if (sample) {
            *((s8 *) (((char *) state) + 0x36)) = (s8) (saved + 1);
        }
    }
}
'''
ROWS = [
    (' ', 'lb $v0, 0x19($s1)', 'lb $v0, 0x19($s1)'),
    (' ', 'bgez $v0, 0xc0', 'bgez $v0, 0xc0'),
    ('r', 'addiu $v0, $zero, 0xf', 'addiu $v1, $zero, 0xf'),
    ('r', 'lb $v1, 0x36($s1)', 'lb $v0, 0x36($s1)'),
    ('r', 'sb $v0, 0x19($s1)', 'sb $v1, 0x19($s1)'),
    ('r', 'move $v0, $v1', 'move $v1, $v0'),
    ('r', 'slti $v1, $v1, 0x64', 'slti $v0, $v0, 0x64'),
    ('r', 'beqz $v1, 0xb4', 'beqz $v0, 0xb4'),
    ('r', 'addiu $v0, $v0, 1', 'addiu $v0, $v1, 1'),
    (' ', 'sb $v0, 0x36($s1)', 'sb $v0, 0x36($s1)'),
]
SRC_EDITS = [("measure(&frame.vector[0]);", "measure(&frame);"), ("measure(&frame.vector[0]);", "measure(&frame.reserved_word);"),
             ("volatile float reserved_word;", "volatile float reserved_word;\n        float next;"), ("s16 saved;", "u8 saved;"), ("s16 saved;", "short saved;"),
             ("s16 saved;", "signed short saved;"), ("s8 sample;", "volatile s8 sample;"), ("s16 saved;", "volatile s16 saved;"), ("measure(&frame.vector[0]);", "measure(&saved);"),
             ("0x36)) =", "0x45)) ="), ("typedef short s16;", "typedef int s16;"), ("typedef signed char s8;", "typedef   signed   char s8;"), ("typedef short s16;", "typedef short int s16;"),
             ("inline static", "static inline"), ("inline static", "static"), ("byte_at((char", "other_at((char"), ("0x64", "0x65"), ("(saved + 1)", "(sample + 1)"), ("s8 sample;", "u8 sample;"),
             ("(sample < 0x64)", "(saved < 0x64)"), ("saved = sample;", "saved = 0;"), ("0xFU", "0xF"), ("apply", "other"), ("reserved_word", "other_word"), ("frame;", "frame, again;"),
             ("measure(&frame.vector[0]);", "measure(&frame.vector[0]);\n    frame.reserved_word = 0;"), ("float vector[3];", "float vector[3];\n        volatile float extra;")]
ROW_EDITS = [("0x36($s1)", "0x45($s1)"), ("$v0, $zero", "$v1, $zero"), ("0xf", "0xe"), ("lb $v1, 0x36", "lb $v0, 0x36"), ("move $v1, $v0", "move $v0, $v1"), ("0x64", "0x65"),
             ("beqz $v0", "beqz $v1"), ("addiu $v0, $v1, 1", "addiu $v0, $v0, 1"), ("0x19($s1)", "0x19($s2)"), ("bgez", "bltz"), ("sb $v0, 0x36", "sb $v1, 0x36")]
HEADERS = ["", "", "", "", "", "", "#define saved replacement", "#define s8 char", "#include <a.h>", "typedef unsigned char s8;"]


def args(rng):
    src = common.mutate(rng, SOURCE, SRC_EDITS)
    rows = [[common.mutate(rng, x, ROW_EDITS, rounds=(0,) * 40 + (1,)) if x else x for x in r] for r in ROWS]
    if rng.random() < .08:
        rows = [r for r in rows if rng.random() < .97]
    if rng.random() < .05:
        rng.shuffle(rows)
    if rng.random() < .03:
        rows = rows[1:]
    if rng.random() < .05:
        rows = [["", "nop", "nop"]] * rng.randint(0, 4) + rows
    return [src, rng.choice(["apply"] * 9 + ["nope"]), rows, rng.choice(HEADERS), rng.choice([65536] * 8 + [64, 400, 600])]


def run(source, name, rows, header, max_bytes):
    return repair.variants(source, name, [tuple(r) for r in rows], header=header, max_bytes=max_bytes)


FUNCTIONS = {"balanced_reset_copy.variants": args}
WRAPPERS = {"balanced_reset_copy.variants": run}
