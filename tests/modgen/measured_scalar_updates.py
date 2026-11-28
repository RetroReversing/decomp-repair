"""Generators for measured_scalar_updates (tests/module_diff.py): the three measured shapes (global byte decrement, packed bytes, field store)."""
import random

PACK = '''andi $v0, $a3, 255
andi $a2, $a2, 255
sll $a2, $a2, 8
addu $v0, $v0, $a2
andi $a1, $a1, 255
sll $a1, $a1, 16
addu $v0, $v0, $a1
sll $a0, $a0, 24
jr $ra
addu $v0, $v0, $a0'''


def annotate(asm, rng):
    lines = asm.strip().splitlines()
    return '\n'.join((f'/* {i*4:06X} {0x80000000+i*4:08X} 00000000 */ ' if rng.random() < .98 else '') + line for i, line in enumerate(lines))


def hexify(rng, text):
    return text if rng.random() < .7 else text.replace(' -8', ' -0x8').replace(', 255', ', 0xFF').replace(', 8', ', 0x8')


def rows_of(rng, n, marker=True):
    return [[rng.choice(['r', 'i']) if marker else ' ', 'x', 'y'] for _ in range(n)]


def global_byte(rng):
    sym = rng.choice(['clockByte', 'D_80001000', 'cnt'])
    n = rng.choice([8, 8, 8, 3, 0x10])
    decl = rng.choice([f'extern u8 {sym};'] * 8 + [f'extern s8 {sym};', f'extern volatile u8 {sym};'])
    amount = rng.choice([str(n)] * 6 + [f'0x{n:x}', f'{n}u', str(n + 1)])
    op = rng.choice(['-='] * 8 + ['+='])
    body = rng.choice([f'{sym} {op} {amount};'] * 6 + [f'{sym} {op} {amount}; g();', ''])
    source = f'{decl}\nvoid f(void) {{ {body} }}\n'
    r1, r2 = rng.choice(['$v1', '$v1', '$a0']), rng.choice(['$v0', '$v0', '$v1'])
    asm = f'''lui {r1}, %hi({sym})
addiu {r1}, {r1}, %lo({sym})
lbu {r2}, {rng.choice(['0', '']) }({r1})
addiu {r2}, {r2}, -{n}
jr $ra
sb {r2}, 0({r1})'''
    if rng.random() < .1:
        asm = asm.replace('sb', 'sh')
    if rng.random() < .1:
        asm = asm.replace(f'%lo({sym})', f'%lo({sym}x)')
    header = rng.choice([''] * 8 + [f'volatile u8 {sym};', f'#define {sym} 3'])
    return [source, 'f' if rng.random() < .95 else 'g', header, 'ido-5.3', rows_of(rng, 5), annotate(hexify(rng, asm), rng)]


def packed(rng):
    a, b, c, d = rng.choice([('a', 'b', 'c', 'd'), ('x0', 'x1', 'x2', 'x3')])
    mask = lambda: rng.choice(['0xFF', '255', '0xff'])
    sh = lambda n: rng.choice([str(n), hex(n)])
    expr = f'return ({d} & {mask()}) + (({c} & {mask()}) << {sh(8)}) + (({b} & {mask()}) << {sh(16)}) + ({a} << {sh(24)});'
    if rng.random() < .1:
        expr = expr.replace('<< 16', '<< 17').replace('<< 0x10', '<< 0x11')
    sig = rng.choice([f's32 f(s32 {a}, s32 {b}, s32 {c}, s32 {d})', f's32 f(s32 {a},s32 {b},s32 {c},s32 {d})', f's32 f(s32 {a}, s32 {b}, s32 {c})'])
    source = f'{sig} {{\n    {expr}\n}}\n'
    asm = PACK if rng.random() < .93 else PACK.replace('255', '254', 1)
    if rng.random() < .3:
        asm = asm.replace(', 255', ', 0xFF').replace(', 8', ', 0x8')
    return [source + ('// __repair_pack_\n' if rng.random() < .03 else ''), 'f', '', rng.choice(['gcc-2.7.2-kmc'] * 9 + ['ido-5.3']), rows_of(rng, 5), annotate(asm, rng)]


def field(rng):
    base = rng.choice(['state', 'obj'])
    local = rng.choice(['count', 'n'])
    dec, wr = rng.choice([(12, 32), (0x10, 0x20), (4, 4)])
    fmt = lambda v: rng.choice([str(v), hex(v)])
    body = rng.choice([f'    u8 {local};\n    {local} = read();\n'] * 6 + [f'    s8 {local};\n', f'    u8 {local};\n    {local} = read(&{local});\n'])
    tail = rng.choice(['    notify();\n'] * 6 + [f'    notify({local});\n', ''])
    source = (f'extern void *{base};\nvoid f(void) {{\n{body}    M2C_FIELD({base}, u8 *, {fmt(dec)}) = (u8) ({local} - 1);\n'
              f'    M2C_FIELD({base}, {rng.choice(["s8", "u8", "s16"])} *, {fmt(wr)}) = 1;\n{tail}}}\n')
    rows = [
        [' ', 'addiu $v0, $v0, -1', 'addiu $v0, $v0, -1'],
        [' ', f'sb $v0, {dec}($v1)', f'sb $v0, {dec}($v1)'],
        ['r', f'lui $v0, %hi({base})', f'lui $v1, %hi({base})'],
        ['r', f'lw $v0, %lo({base})($v0)', f'lw $v1, %lo({base})($v1)'],
        ['r', 'addiu $v1, $zero, 1', 'addiu $v0, $zero, 1'],
        [' ', 'jal notify', 'jal notify'],
        ['r', f'sb $v1, {wr}($v0)', f'sb $v0, {wr}($v1)'],
    ]
    if rng.random() < .1:
        rows[rng.randrange(7)][rng.choice([1, 2])] = rng.choice(['nop', 'jal x'])
    if rng.random() < .05:
        rows[3][0] = ' '
    return [source, 'f', '', 'gcc-2.7.2-kmc', rows, '']


def args(rng):
    return rng.choice([global_byte, packed, field, field])(rng)


FUNCTIONS = {"measured_scalar_updates.variants": args}
