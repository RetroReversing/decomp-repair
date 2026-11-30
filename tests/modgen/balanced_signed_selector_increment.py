"""Generators for balanced_signed_selector_increment: the module's own test source and measured rows, mutated so each check fires or not."""
from decomprepair import balanced_signed_selector_increment as _m

HEADER = ""
SOURCE = '''
static inline s8 byte_at(char *p, int offset)
{
    return *((s8 *) (p + offset));
}
void adjust(char *record)
{
    unsigned short mode;
    s16 snapshot;
    s8 count;
    mode = byte_at((char *) record, 0x17e);
    switch (mode) {
    case 0: case 1: break;
    case 2: case 3: act(); break;
    }
    count = byte_at((char *) record, 0x307);
    *((u8 *) (((char *) record) + 0x197)) = 0xfU;
    if (count < 100) {
        *((s8 *) (((char *) record) + 0x307)) = (s8) (count + 1);
    }
}
'''
ROWS = [
    ('r', 'lb $v1, 0x17e($s1)', 'lb $v0, 0x17e($s1)'),
    ('>', '', 'andi $v1, $v0, 0xffff'),
    ('|', 'bltz $v1, 0x210 [bytes 04600043]', 'bltz $v1, 0x210 [bytes 04600042]'),
    (' ', 'slti $v0, $v1, 2', 'slti $v0, $v1, 2'),
    ('|', 'bnez $v0, 0x210 [bytes 14400041]', 'bnez $v0, 0x210 [bytes 14400040]'),
    (' ', 'slti $v0, $v1, 4', 'slti $v0, $v1, 4'),
    ('|', 'beqz $v0, 0x210 [bytes 1040003f]', 'beqz $v0, 0x210 [bytes 1040003e]'),
    (' ', 'nop', 'nop'),
    (' ', 'lb $v1, 0x307($s1)', 'lb $v1, 0x307($s1)'),
    (' ', 'sb $v0, 0x197($s1)', 'sb $v0, 0x197($s1)'),
    ('<', 'move $v0, $v1', ''),
    ('r', 'slti $v1, $v1, 0x64', 'slti $v0, $v1, 0x64'),
    ('r', 'beqz $v1, 0x320', 'beqz $v0, 0x320'),
    ('r', 'addiu $v0, $v0, 1', 'addiu $v0, $v1, 1'),
    (' ', 'sb $v0, 0x307($s1)', 'sb $v0, 0x307($s1)'),
]
SRC_MUT = [
    ("0x307", "0x308"), ("case 0:", "case 65535:"), ("return *((s8 *) (p + offset));", "return foo(p, offset);"), ("count + 1);", "count + 1);\n        observe(snapshot);"),
    ("count + 1);", "count + 1);\n        observe(count);"), ("s16 snapshot;", "int snapshot;"), ("s16 snapshot;", "short snapshot;"), ("s16 snapshot;", "signed short snapshot;"),
    ("unsigned short mode;", "int mode;"), ("s8 count;", "u8 count;"), ("< 100", "< 200"), ("< 100", "< 0"), ("case 2: case 3:", "case 2: case 2:"), ("case 0: case 1:", "case 0: case 1: case 4:"),
    ("0x17e", "0x17f"), ("0xfU", "0xf"), ("static inline s8", "inline static s8"), ("static inline s8", "static s8"), ("(s8) (count + 1)", "(u8) (count + 1)"),
    ("s8 count;", "s8 count; s8 other;"), ("mode = byte_at", "mode = 1; mode = byte_at"), ("0x197", "0x198"), ("act();", "mode = 2;"), ("count = byte_at", "snapshot = 1; count = byte_at"),
    ("*((s8 *) (((char *) record) + 0x307))", "*((u8 *) (((char *) record) + 0x307))"), ("(char *) record, 0x307", "(char *) record, 0307"),
]
HEADERS = [HEADER] * 10 + ["#define count x", "typedef volatile s8 s8;", "typedef volatile s16 s16;", "#include <x.h>"]


def mutate_rows(rng, rows):
    rows = [tuple(r) for r in rows]
    for _ in range(rng.choice([0, 0, 0, 1, 1, 2])):
        k = rng.random()
        i = rng.randrange(len(rows))
        mark, left, right = rows[i]
        if k < .25:
            del rows[i]
        elif k < .45:
            rows[i] = (mark, left.replace("0x307", "0x308").replace("$v1", "$v0", 1), right)
        elif k < .6:
            rows[i] = (mark, left, right.replace("$v1", "$v0", 1))
        elif k < .7:
            rows[i] = (mark, "", right)
        elif k < .8:
            rows[i] = (mark, left, "")
        elif k < .9:
            rows = rows[rng.randrange(len(rows)):] if rng.random() < .5 else rows[:rng.randrange(len(rows)) + 1]
        else:
            rows[i], rows[(i + 1) % len(rows)] = rows[(i + 1) % len(rows)], rows[i]
        if not rows:
            rows = [("r", "nop", "nop")]
    return rows


def args(rng):
    src = SOURCE
    for _ in range(rng.choice([0, 0, 0, 1, 1, 2])):
        old, new = rng.choice(SRC_MUT)
        src = src.replace(old, new, 1)
    return [src, "adjust" if rng.random() < .97 else "other", [list(r) for r in mutate_rows(rng, ROWS)], rng.choice(HEADERS)]


FUNCTIONS = {"balanced_signed_selector_increment.variants": args}
WRAPPERS = {"balanced_signed_selector_increment.variants": lambda s, n, r, h: _m.variants(s, n, r, header=h)}
