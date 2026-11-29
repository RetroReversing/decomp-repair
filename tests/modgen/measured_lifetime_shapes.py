"""Generators for measured_lifetime_shapes (tests/module_diff.py): the five measured shapes (guarded local return, post-call reset,
float branch carrier, short call, split counter update), each with the diff rows its Python checks and random mutations of both."""
NAME = "func_80001234"


def row(marker, want, have=None):
    return [marker, want, want if have is None else have]


def filler(rng, n):
    return [row(' ', rng.choice(['nop', 'addiu $sp, $sp, -0x20', 'sw $ra, 0x1c($sp)', 'lw $v0, 4($a0)', 'addu $v0, $v0, $a1']))
            for _ in range(n)]


def guarded(rng):
    n = rng.randint(8, 14)
    rows = filler(rng, n)
    c = rng.randint(3, n - 3) if rng.random() < .9 else rng.randint(1, n - 1)
    at = (c + 1) * 4 if rng.random() < .93 else (c + 2) * 4
    reg = rng.choice(['$v0', '$v1', '$a0', '$t1'])
    idx = rng.randint(0, 2)
    rows[idx] = row(rng.choice(['r', 'i']), f'beqz {reg}, 0x{at:x}', f'beqz {reg if rng.random() < .93 else "$v0"}, 0x{c * 4:x}')
    rows[c] = row(' ', rng.choice(['move $v0, $s0'] * 9 + ['move $v0, $s9', 'move $v1, $s0']))
    if c + 1 < n:
        rows[c + 1] = row(' ', rng.choice(['lw $ra, 0x1c($sp)'] * 9 + ['lw $s0, 0x1c($sp)']))
    local = rng.choice(['r', 'ret', 'x'])
    ty = rng.choice(['s32', 'int', 'u8', 'f32'])
    extra = rng.choice([''] * 6 + ['    if (a == 2) goto done;\n', '    h(r);\n'])
    inner = rng.choice([f'        {local} = g(a);\n', f'        {local} = g(a);\n        h({local});\n', f'        g(a);\n', f'        {local} = a;\n'])
    ret = rng.choice([f'    return {local};\n'] * 8 + ['    return a;\n'])
    src = f'int {NAME}(int a) {{\n    {ty} {local};\n{extra}    if (a) {{\n{inner}    }}\n{ret}}}\n'
    if rng.random() < .1:
        src = src.replace('    if (a)', f'    g({local});\n    if (a)')
    return [src, NAME if rng.random() < .96 else 'zz', '', 'gcc-2.7.2-kmc', rows]


def reset(rng):
    first = rng.randint(0, 3)
    n = rng.randint(first + 3, first + 7)
    rows = filler(rng, n)
    s = rng.choice(['$s0', '$s1', '$s7'])
    rows[first] = row('r', 'move $a0, ' + s, 'move ' + s + ', $zero')
    rows[first + 1] = row('r', 'move ' + s + ', $zero', 'move $a0, ' + s)
    if rng.random() < .93 and first + 2 + rng.randint(0, 2) < n:
        rows[min(n - 1, first + 2 + rng.randint(0, 2))] = row(' ', rng.choice(['jal h', 'jal h', 'jal h_2', 'jalr $t9']))
    if rng.random() < .1:
        rows[min(n - 1, first + 2)] = row(' ', rng.choice(['beqz $v0, 8', 'b 0x40', 'jal k']))
    local = rng.choice(['x', 'count'])
    pre = ''.join(f'    t{k} = a + {k};\n' for k in range(rng.choice([0, 1, 1, 2, 3])))
    call = rng.choice(['    r = h(a, 3);\n', '    r = h(a, 3);\n', '    M2C_FIELD(p, u8 *, 4) = h(a);\n', f'    r = h({local});\n', '    h(a);\n'])
    declare = rng.choice([f'    s32 {local};\n'] * 8 + [f'    {local} = 5;\n    s32 {local};\n', ''])
    body = f'{declare}    {local} = 0;\n{pre}{call}'
    if rng.random() < .1:
        body += f'    g({local});\n'
    if rng.random() < .1:
        body = '    goto L;\n' + body
    src = f'void {NAME}(s32 a) {{\n{body}}}\n'
    return [src, NAME if rng.random() < .96 else 'zz', '', 'gcc-2.7.2-kmc', rows]


def carrier(rng):
    keep, reuse = rng.choice([('$f0', '$f2'), ('$f12', '$f14'), ('$f2', '$f12'), ('$f0', '$f0')])
    rows = filler(rng, rng.randint(1, 4))
    store = rng.choice(['swc1 {k}, 0($a0)', 'swc1 {k}, 4($a0)', 'swc1 {k}, 0({k})'])
    rows += [row('r', f'cvt.s.d {keep}, {reuse}', f'cvt.s.d {reuse}, {reuse}' if rng.random() < .94 else f'cvt.s.d {keep}, {keep}'),
             row('r', f'mtc1 $at, {keep}', f'mtc1 $at, {reuse}'),
             row('r', store.format(k=keep), store.format(k=keep).replace(keep + ',', reuse + ',', 1) if rng.random() < .95 else store.format(k=keep))]
    rows += filler(rng, rng.randint(0, 2))
    if rng.random() < .1:
        rows.insert(rng.randint(0, len(rows)), row('r', 'nop', 'sll $zero, $zero, 0'))
    n, w = rng.choice([('f32', 'f64'), ('float', 'double'), ('f32', 'double')])
    res, tmp, ptr = rng.choice([('result', 'temp', 'p'), ('r', 't', 'ptr'), ('v', 'v', 'p'), ('r', 'p', 'p')])
    ret = rng.choice([f'{res} = 1.0f;', f'{res} = 1.0F;', f'{res} = 2.0f;'])
    src = (f'void {NAME}({n} *{ptr}, {w} a, {w} b) {{\n    {n} {res};\n    {w} {tmp};\n    {tmp} = ({w}) *{ptr};\n'
           f'    if ({tmp} < a) {{\n        {res} = ({n}) ({tmp} + b);\n    }} else {{\n        {ret}\n    }}\n    *{ptr} = {res};\n}}\n')
    if rng.random() < .1:
        src = src.replace(f'({n}) ({tmp} + b)', f'({n}) ({tmp} + b) + {tmp}')
    return [src, NAME if rng.random() < .96 else 'zz', '', 'gcc-2.7.2-kmc', rows]


def short(rng):
    first = rng.randint(0, 2)
    last = first + rng.randint(2, 6)
    n = last + rng.randint(1, 3)
    rows = filler(rng, n)
    delta = rng.choice(['4', '0x10', '8', '4u', '0X8'])
    rows[first] = row('r', 'move $a3, $a0', 'move $a2, $a0')
    rows[last] = row('r', f'addiu $a1, $a3, {delta}', f'addiu $a1, $a2, {delta if rng.random() < .95 else "4"}')
    rows[last - 2] = row(' ', 'move $a0, $a1')
    rows[last - 1] = row(' ', rng.choice(['jal callee'] * 9 + ['jalr $t9']))
    for k in range(first + 1, last - 2):
        rows[k] = row(' ', rng.choice(['sw $ra, 0x14($sp)'] * 9 + ['sw $a0, 0x14($sp)']))
    toolchain = rng.choice(['ido-7.1'] * 8 + ['ido-5.3', 'gcc-2.7.2-kmc'])
    ints = rng.choice(['s32', 'int', 'M2C_UNK', 'u32'])
    proto = rng.choice([f'void callee({ints}, {ints}, {ints}); /* extern */\n'] * 7 +
                       [f'void callee({ints}, {ints}); /* extern */\n', f'void callee({ints}, {ints}, {ints});\n', ''])
    arg = rng.choice(['a'] * 9 + ['b'])
    src = f'{proto}void {NAME}({ints} a, {ints} b) {{\n    callee(b, a + {delta}, {arg});\n}}\n'
    header = rng.choice([''] * 9 + ['void callee(int);'])
    return [src, NAME if rng.random() < .96 else 'zz', header, toolchain, rows]


def split(rng):
    def lines(off, mode):
        a3 = '$a3' if mode == 'target' else '$a0'
        return ['addiu $sp, $sp, -8', 'move $a3, $a0' if mode == 'target' else '', f'lw $a2, {off}({a3})', 'addiu $t6, $a2, 1',
                f'sw $t6, {off}({a3})', 'sll $t7, $a2, 2', 'addu $t8, $a0, $t7', 'sw $a1, 8($t8)',
                'b .L28' if mode == 'target' else 'b .L24', 'nop', 'addiu $sp, $sp, 8', 'jr $ra', 'nop']
    off = rng.choice(['4', '4', '0x4', '12', '0xc'])
    target, old = lines(off, 'target'), lines(off if rng.random() < .95 else '8', 'old')
    rows = [[' ' if t == o else 'r', t, o] for t, o in zip(target, old)]
    if rng.random() < .1:
        rows.pop()
    base, element, idx, field, arr = rng.choice([('base', 'elem', 'idx', 'count', 'items'), ('b', 'e', 'i', 'n', 'a'), ('b', 'e', 'b', 'n', 'a')])
    reg = rng.choice(['register s32', 'register s32', 'register int', 's32'])
    src = (f'void {NAME}(Foo *{base}, Bar *{element}) {{\n    {reg} {idx};\n    {idx} = {base}->{field};\n'
           f'    {base}->{field} = {idx} + 1;\n    {base}->{arr}[{idx}] = {element};\n}}\n')
    if rng.random() < .1:
        src = src.replace('Foo *', 'int ')
    header = rng.choice([''] * 9 + ['int __repair_counter_base;'])
    return [src, NAME if rng.random() < .96 else 'zz', header, rng.choice(['ido-7.1'] * 9 + ['ido-5.3']), rows]


def variants(rng):
    return rng.choice([guarded, reset, carrier, short, split])(rng)


FUNCTIONS = {"measured_lifetime_shapes.variants": variants}
