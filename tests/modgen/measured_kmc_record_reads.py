"""Generators for measured_kmc_record_reads (tests/module_diff.py): the four measured row shapes of tests/test_measured_kmc_record_reads.py,
built with random symbols and offsets, then perturbed. `resolve` is a dict of symbol -> address (WRAPPERS passes its `.get`)."""
from decomprepair.measured_kmc_record_reads import variants as _variants


def measured(ops):
    return [(' ', op, op) for op in ops]


def snapshot(rng):
    flags, hook, mask = rng.choice([32, 36]), rng.choice([40, 44]), rng.choice([4, 8, "0x4"])
    shared = rng.choice(["published", "pub2"])
    pair = (f'lui $at, %hi({shared})', f'sw $v0, %lo({shared})($at)')
    cb = rng.choice(["work", "job"])
    old_new = [(f'lw $a0, {flags}($v0)', f'lw $v1, {flags}($v0)'), (f'lui $v1, %hi({cb})', f'lui $a0, %hi({cb})'),
               (f'addiu $v1, $v1, %lo({cb})', f'addiu $a0, $a0, %lo({cb})')]
    end = [(f'sw $v1, {hook}($v0)', f'sw $a0, {hook}($v0)'), (f'ori $a0, $a0, {mask}', f'ori $v1, $v1, {mask}'), (f'sw $a0, {flags}($v0)', f'sw $v1, {flags}($v0)')]
    rows = measured(['nop'] * rng.choice([19, 19, 18]))
    rows += [('o', '', x) for x in pair] + [('r', a, b) for a, b in old_new]
    rows += [('o', x, '') for x in pair] + [('r', a, b) for a, b in end]
    source = f'''
void f(void *obj) {{
    M2C_FIELD(&owner, void **, {rng.choice([28, 32, "0x1c"])}) = obj;
    M2C_FIELD(obj, M2C_UNK **, {hook}) = &{rng.choice([cb, cb, "other"])};
    M2C_FIELD(obj, s32 *, {flags}) = (s32) (M2C_FIELD(obj, s32 *, {flags}) | {rng.choice([mask, 4])});
}}
'''
    return source, rows, {'owner': 0x80000000, 'published': 0x8000001c, 'pub2': rng.choice([0x8000001c, 0x80000020])}


def tables(rng):
    rows = []
    n = rng.choice([4, 4, 4, 3])
    for i in range(n):
        rows += measured((f'lui $v1, %hi(key{i})', f'lbu $v1, %lo(key{i})($v1)', 'sll $v0, $v1, 1', 'addu $v0, $v0, $v1'))
        rows += [('i', 'sll $v0, $v0, 2', rng.choice(['sll $v0, $v0, 4'] * 5 + ['sll $v0, $v0, 0x4', 'sll $v0, $v0, 3'])),
                 ('i', 'lui $a1, %hi(table)', rng.choice(['lui $a1, %hi(scaled)'] * 5 + ['lui $a1, %hi(other)']))]
        rows += measured(('addu $a1, $a1, $v0',))
        rows += [('i', 'lhu $a1, %lo(table)($a1)', 'lhu $a1, %lo(scaled)($a1)')]
        rows += measured(('jal send', 'addiu $a0, $zero, 5'))
    stride = rng.choice(["12"] * 5 + ["16", "0xc"])
    source = 'void f(void) {\n' + ''.join(
        f'    send(5, *(&ctx + 96 + (M2C_FIELD(&ctx, u8 *, {32 + i + rng.choice([0] * 9 + [1])}) * {stride})));\n' for i in range(n)) + '}\n'
    if rng.random() < .1:
        source = source.replace("void f", "int f")
    return source, rows, {'ctx': 0x80000000, 'table': rng.choice([0x80000060, 0x80000020]), **{f'key{i}': 0x80000020 + i for i in range(4)}}


def guarded(rng):
    rows = measured(('nop',) * 13)
    rows += measured((
        'sltu $a2, $zero, $v0', 'srl $v0, $a0, 8', 'andi $v0, $v0, 3', 'bne $v0, $v1, 44',
        'move $a1, $a2', 'andi $v0, $a0, 15', 'xor $v0, $v0, $a3', 'sltu $v0, $zero, $v0',
        'negu $v0, $v0', 'and $a1, $a2, $v0', 'andi $v0, $a1, 255', 'bnez $v0, 116', 'nop',
        'lui $at, %hi(flag)', 'sb $zero, %lo(flag)($at)', 'jal notify', 'nop', 'jal flush', 'nop'))
    for j in range(7):
        rows[j] = ('r', rows[j][1], 'different preparatory register')
    rows.insert(14, ('>', '', rng.choice(['move $a2, $t0'] * 6 + ['move $a2, $t1'])))
    callee = rng.choice(["notify"] * 6 + ["other"])
    decl = rng.choice(["M2C_UNK", "s32", "void", "int"])
    source = f'''
{decl} {callee}(u32, s32, s32, s8);
void f(s32 status, s32 seen, s8 slot) {{
    if (!(status & 0xFF)) {{
        M2C_FIELD(&publish, s8 *, {rng.choice([4, 4, 8])}) = 0;
        {rng.choice(["notify"] * 6 + ["other"])}(M2C_FIELD(&state, u32 *, 8), status, seen, slot);
        {rng.choice(["flush"] * 6 + ["other2"])}();
    }}
}}
'''
    if rng.random() < .1:
        source += f"void g(void) {{ {callee}(1, 2, 3, 4); }}\n"
    return source, rows, {'publish': 0x80001000, 'flag': rng.choice([0x80001004, 0x80001004, 0x80001008])}


def arm(rng):
    rows = measured(['nop'] * 3)
    tail = []
    stride = rng.choice(["56"] * 6 + ["60", "0x38"])
    for i in range(13):
        field = 24 + 4 * i
        rows += [('r', 'addu $v0, $v0, $v1', 'addu $v1, $v1, $v0'), ('r', f'lw $v0, {field}($v0)', f'lw $v0, {field}($v1)')]
        if rng.random() < .03:
            rows[-1] = ('r', f'lw $v0, {field}($v0)', f'lw $v0, {field}($v0)')
        tail.append(f'if (bits & {1 << (i + 1)}) {{ out |= M2C_FIELD((data + (index * {stride})), s32 *, {field + (1 if rng.random() < .02 else 0)}); }}')
    if rng.random() < .3:
        rows = rows[:3] + [(t, l.replace("0x", ""), r) for t, l, r in rows[3:]]
    source = '''
extern s32 data;
s32 f(s32 bits, s32 index) {
    char *addr;
    s32 out = 0;
    if (bits & 1) {
        addr = (char *)((data + (index * 56)));
        out = M2C_FIELD(addr, s32 *, 20);
    }
''' + '\n'.join(tail) + '\nreturn out;\n}'
    if rng.random() < .1:
        source = source.replace("extern s32 data;", "")
    return source, rows, None


def args(rng):
    source, rows, resolve = rng.choice([snapshot, tables, guarded, arm, arm])(rng)
    rows = list(rows)
    if rng.random() < .15:
        k = rng.randrange(len(rows))
        rows[k] = (rng.choice([' ', 'r', 'o', 'i']), rows[k][1], rows[k][2] if rng.random() < .5 else "x")
    if rng.random() < .05:
        rows = rows[:rng.randint(0, len(rows))]
    if resolve is not None and rng.random() < .15:
        resolve = dict(resolve)
        resolve.pop(rng.choice(list(resolve)), None)
    if resolve is not None and rng.random() < .05:
        resolve = None
    return [source, "f" if rng.random() < .97 else "g", rng.choice(["", "", "extern s32 table;", "void notify(u32, s32, s32, s8);"]), rows,
            None if resolve is None else resolve]


def _run(source, name, header, rows, resolve):
    return _variants(source, name, header, rows, None if resolve is None else resolve.get)


FUNCTIONS = {"measured_kmc_record_reads.variants": args}
WRAPPERS = {"measured_kmc_record_reads.variants": _run}
