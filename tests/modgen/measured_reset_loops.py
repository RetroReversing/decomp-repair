"""Generators for measured_reset_loops (tests/module_diff.py): the module's own test source, mutated."""
from . import common

SOURCE = '''
#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))
void reset(void *base) {
    s32 saved;
    u32 first;
    u32 second;
    void *p;
    void *q;
    saved = M2C_FIELD(base, s32 *, 0);
    first = 0;
    p = base;
    do {
        M2C_FIELD(p, s16 *, 24) = 0;
        first += 1;
        p += 2;
    } while (first < 2U);
    second = 0;
    q = base;
    do {
        M2C_FIELD(q, s8 *, 6) = 0;
        second += 1;
        q = base + second;
    } while (second < 4U);
    clear(M2C_FIELD(base, s32 *, 16), saved);
}
'''
ROWS = [
    ('o', 'lw $a0, 0x10($s0)', ''),
    (' ', 'sb $zero, 6($v0)', 'sb $zero, 6($a0)'),
    ('o', '', 'lw $a0, 0x10($s0)'),
]
SWAPS = [
    ("void *base", "volatile void *base"), ("s16 *, 24", "s16 *, 16"), ("s8 *, 6", "s8 *, 16"),
    ("clear(M2C_FIELD", "use(q); clear(M2C_FIELD"), ("clear(M2C_FIELD", "use(second); clear(M2C_FIELD"),
    ("saved = M2C_FIELD", "use(&base); saved = M2C_FIELD"), ("(*(type_ptr)", "(effect(), *(type_ptr)"),
    ("u32 first;", "s32 first;"), ("s32 saved;", "u32 saved;"), ("second < 4U", "second < 40U"), ("second < 4U", "second < 4UL"),
    ("first < 2U", "first < 0x2"), ("s8 *, 6", "s8 *, 0x6"), ("s32 *, 16", "s32 *, 0x10"), ("p += 2", "p += 3"), ("q = base + second", "q = base + first"),
    ("saved = M2C", "/* x */ saved = M2C"), ("void *q;", "void *q, *r;"), ("void *p;", "int p;"), ("s32 *, 16), saved", "s32 *, 016), saved"), ("clear", "second"),
    ("s16 *, 24", "s16 *, 08"),
]


def variants(rng):
    src = SOURCE
    for _ in range(rng.choice([0, 0, 0, 0, 1, 1, 2])):
        a, b = rng.choice(SWAPS)
        src = src.replace(a, b, 1)
    header = rng.choice([""] * 8 + ["#define clear(x,y) other(x,y)", "typedef volatile int s32;", "int x;", "#define __repair_reset_head 1"])
    rows = [list(r) for r in ROWS]
    k = rng.random()
    if k < .1:
        rows = []
    elif k < .2:
        rows[0][1] = rng.choice(["lw $a0, 16($s3)", "lw $a1, 0x10($s0)", "lw $a0, 0x14($s0)", "lw  $a0,  0x10($s7)", "lw $a0, 0x10($t0)"])
    elif k < .3:
        rows[2][2] = rng.choice(["lw $a0, 16($s0)", "lw $a0, 0x10($s1)", ""])
    elif k < .35:
        rows.append(["o", "", "lw $a0, 0x10($s0)"])
    elif k < .4:
        rows[0][2] = "nop"
    if rng.random() < .05:
        src = src + common.c_text(rng, 3)
    name = "reset" if rng.random() < .95 else "missing"
    return [src, name, header, [tuple(r) for r in rows]]


FUNCTIONS = {"measured_reset_loops.variants": variants}
