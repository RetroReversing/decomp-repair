"""Generators for guard_reset_scheduling (tests/module_diff.py): the test's source/rows shape with random mutations."""

SOURCE = '''
extern volatile s32 flag;
extern volatile s32 limit;
extern s32 x, y, a, b;
void f(void) {
    s32 index;
    do { { s32 first = a; s32 second = b; x = first; y = second; } flag = 0; index = 0; } while (0);
    if (limit > 0) {
        do { index++; } while ((s32)(u16)index < limit);
    }
}
'''


def rows(rng):
    reg = rng.choice(["$v0", "$v0", "$v1"])
    base = rng.choice(["$at", "$at", "$t0"])
    r = [
        ('o', '', f'lui {base}, %hi(flag)'),
        ('o', '', f'sw $zero, %lo(flag)({base})'),
        (' ', f'lui {reg}, %hi(limit)', f'lui {reg}, %hi(limit)'),
        (' ', f'lw {reg}, %lo(limit)({reg})', f'lw {reg}, %lo(limit)({reg})'),
        ('o', f'lui {base}, %hi(flag)', ''),
        ('o', f'sw $zero, %lo(flag)({base})', ''),
        ('i', f'blez {reg}, 0x48', f'blez {reg}, 0x4c'),
    ]
    k = rng.random()
    if k < .3:
        r = [('o', '', 'move $s1, $zero')] + r + [('o', 'move $s1, $zero', 'andi $v0, $s1, 0xffff')]
    elif k < .4:
        r = [('o', '', 'move $s1, $zero')] + r + [('o', 'move $s2, $zero', 'andi $v0, $s1, 0xffff')]
    k = rng.random()
    if k < .08:
        r = r[2:]
    elif k < .14:
        r[1] = (r[1][0], r[1][1], 'sw $zero, 4($at)')
    elif k < .2:
        r[6] = (r[6][0], 'beqz $v0, 0x48', r[6][2])
    elif k < .25:
        r[2] = (r[2][0], 'lui $a0, %hi(limit)', r[2][2])
    return r


def args(rng):
    src = SOURCE
    k = rng.random()
    if k < .08:
        src = src.replace('volatile s32 limit', 's32 limit')
    elif k < .14:
        src = src.replace('< limit', '< 5')
    elif k < .2:
        src = src.replace('if (limit', 's32 limit; if (limit')
    elif k < .26:
        src = src.replace('    }\n}', '    } else {}\n}')
    elif k < .3:
        src = src.replace('s32 index;', 's32 index; s32 initial_bound;')
    header = rng.choice(["", "", "", "#define initial_bound 5", "int initial_bound_;"])
    return [src, rng.choice(["f"] * 12 + ["g"]), header, rows(rng)]


FUNCTIONS = {"guard_reset_scheduling.variants": args}
