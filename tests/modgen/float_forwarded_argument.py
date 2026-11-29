"""Generators for float_forwarded_argument: the producer/consumer float pair around an if/else, with the target's assembly rows."""

SOURCE = '''
f32 compute(void);
void f(void *object, int condition) {
    f32 amount;
    f32 result;
    amount = read_amount();
    if (condition) {
        result = 0.0f;
        adjust(object);
    } else {
        prepare(object);
        result = compute();
    }
    apply(object, amount, result);
}
'''

ROWS = [
    'jal compute',
    'mov.s $f12, $f24',
    'mfc1 $a1, $f24',
    'mfc1 $a2, $f0',
    'move $a0, $s2',
    'jal apply',
    'nop',
]

EDITS = [("        result = 0.0f;\n        adjust(object);", "        adjust(object);\n        result = 0.0f;"), ("        adjust(object);", "        record(&amount);\n        adjust(object);"),
         ("        adjust(object);", "        record(result);\n        adjust(object);"), ("        adjust(object);", "        if (retry()) goto elsewhere;\n        adjust(object);"),
         ("f32 compute(void);", "extern float compute( void );"), ("f32 compute(void);", "f32 compute(int);"), ("f32 compute(void);\n", "f32 compute(void);\nf32 compute(void);\n"),
         ("result = 0.0f;", "result = 0.0F;"), ("result = 0.0f;", "result = 1.0f;"), ("        prepare(object);\n", ""), ("compute()", "other()"),
         ("apply(object, amount, result)", "apply(object, amount, amount)"), ("    f32 amount;\n", "    f32 amount = 0;\n"), ("    f32 result;\n", ""),
         ("} else {", "} else if (x) {"), ("        prepare(object);", "        return;"), ("    apply(object, amount, result);", "    apply(object, amount, result);\n    amount = result;"),
         ("amount = read_amount();", "amount = read_amount(); result = 2.0f;"), ("compute()", "compute(  )"), ("float", "f32")]


def asm(rows):
    return '\n'.join(f'/* {index*4:06X} {0x80000000+index*4:08X} 00000000 */ {op}' for index, op in enumerate(rows))


def args(rng):
    src = SOURCE
    for _ in range(rng.choice([0, 0, 0, 1, 1, 2])):
        old, new = rng.choice(EDITS)
        src = src.replace(old, new, 1)
    if rng.random() < .2:
        src = src.replace("    apply(object, amount, result);\n}", "    apply(object, amount, result);\n}\nvoid g(int c) {\n    if (c) { x(); } else { y(); }\n    z(a, b, c);\n}")
    rows = list(ROWS)
    r = rng.random()
    if r < .08:
        rows[2] = 'mfc1 $a1, $f22'
    elif r < .16:
        rows[3] = 'mfc1 $a2, $f2'
    elif r < .22:
        rows[4] = 'jal notify'
    elif r < .27:
        rows[1] = 'mov.s $fa0, $f24'
    elif r < .3:
        rows = rows[:1] + rows[2:]
    elif r < .34:
        rows = rows + ['jal compute']
    elif r < .38:
        rows[3] = 'mfc1 $a2, $fv0'
    elif r < .41:
        rows[5] = 'jalr $t9'
    a = asm(rows)
    if rng.random() < .04:
        a = rng.choice(["", None])
    return [src, "f" if rng.random() < .96 else "g", a]


FUNCTIONS = {"float_forwarded_argument.variants": args}
