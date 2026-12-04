"""Generators for natural_pointer_spill: the module's own test source and rows (a spilled pointer reloaded twice, a shared zero passed to calls), mutated."""
from decomprepair import natural_pointer_spill as _m

SOURCE = """
int reset(void *, int);
void use(void *);
void f(void *p) {
    void *saved;
    union { unsigned int bits; float number; } cleared;
    struct {
        float local;
        unsigned int padding;
        void *room;
    } frame;
    saved = *((void **) (((char *) p) + 0x18));
    frame.room = saved;
    use(frame.room);
    use(frame.room);
    cleared.bits = (unsigned int)p & ~(unsigned int)p;
    frame.local = 0.0f;
    {
        reset(p, 0);
        use(frame.room);
        reset(p, 0);
        use(frame.room);
        reset(p, 0);
        cleared.bits = 0;
        reset(p, 0);
    }
}
"""
ROWS = [
    ('r', 'lw $t0, 0x18($s2)', 'lw $v0, 0x18($s2)'),
    (' ', 'move $s3, $s2', 'move $s3, $s2'),
    ('r', 'sw $t0, 0x50($sp)', 'sw $v0, 0x50($sp)'),
    *[(' ', 'jal reset', 'jal reset'), (' ', 'move $a1, $zero', 'move $a1, $zero')] * 4,
    *[('r', 'lw $t0, 0x50($sp)', 'lw $v0, 0x50($sp)'),
      ('r', 'lw $v0, 0x10($t0)', 'lw $v0, 0x10($v0)')] * 2,
]
EXTRA = [(' ', 'move $s7, $zero', 'move $s7, $zero'), ('r', 'sw $s7, 0x20($sp)', 'sw $zero, 0x20($sp)')]
SRC_MUT = [
    ('    cleared.bits = ', '    if (!p) goto entered;\n    cleared.bits = '), ('use(frame.room);', 'use(&frame.room);'), ('use(frame.room);', 'use(&frame);'),
    ('use(frame.room);', 'use(frame.room); (frame.room) = p;'), ('cleared.bits = 0;', 'cleared.bits = 1;'), ('cleared.bits = 0;', '(cleared.number) = 1.0f;'),
    ('cleared.bits = 0;', 'use(&cleared.bits);'), ('cleared.bits = 0;', 'use(&p);'), ('0x18', '0x1c'), ('void *saved;', 'int saved;'), ('unsigned int padding;', 'unsigned int pad2;'),
    ('        void *room;\n', '        void *room;\n        int more;\n'), ('reset(p, 0);', 'reset(p, 1);'), ('int reset(void *, int);', 'int reset(void *, long);'), ('int reset(void *, int);', 'int reset(void *, s32 x);'),
    ('int reset(void *, int);', 'int reset(void *, int);\nint reset(void *, s32);'), ('union { unsigned int bits; float number; }', 'union { u32 bits; f32 number; }'), ('float local;', 'volatile float local;'),
    ('frame.local = 0.0f;', 'frame.local = 0.0f; frame.local = 0.0f;'), ('frame.local = 0.0f;', ''), ('    frame.room = saved;\n', '    frame.room = saved;\n    frame.room = saved;\n'),
    ('        reset(p, 0);\n        use(frame.room);\n        reset(p, 0);\n        use(frame.room);\n        reset(p, 0);', '        reset(p, 0);\n        use(frame.room);\n        reset(p, 0);'),
    ('(unsigned int)p & ~(unsigned int)p', '(unsigned int)p'), ('    {\n        reset', '    switch (1) { default: ; }\n    {\n        reset'), ('void f(void *p) {', 'void f(void *q, void *p) {'),
    ('void *saved;\n', 'void *saved;\n    void *saved2;\n'), ('        use(frame.room);\n        reset(p, 0);\n        use(frame.room);', '        use(frame.room);\n        reset(p, 0);\n        use(frame.room); frame.room++;'),
]
HEADERS = [""] * 14 + ["#define use(x) f(x)", "#define char int", "#define frame fr", "#define reset(a, b) go(a, b)"]


def mutate_rows(rng, rows):
    rows = [tuple(r) for r in rows]
    if rng.random() < .3:
        rows = rows + EXTRA
    for _ in range(rng.choice([0, 0, 0, 1, 1, 2])):
        k = rng.random()
        i = rng.randrange(len(rows))
        mark, left, right = rows[i]
        if k < .25:
            del rows[i]
        elif k < .4:
            rows[i] = (mark, left.replace("0x50", "0x54"), right)
        elif k < .5:
            rows[i] = (mark, left, right.replace("$v0", "$t0"))
        elif k < .6:
            rows[i] = (mark, left.replace("$zero", "$a2"), right)
        elif k < .7:
            rows = rows[rng.randrange(len(rows)):] if rng.random() < .5 else rows[:rng.randrange(len(rows)) + 1]
        elif k < .8:
            rows[i] = (mark, left.replace("0x18", "0x1c"), right)
        elif k < .9:
            rows[i:i] = [rows[i]]
        else:
            rows[i], rows[(i + 1) % len(rows)] = rows[(i + 1) % len(rows)], rows[i]
        if not rows:
            rows = [("r", "lw $a0, 0($a1)", "lw $a0, 4($a1)")]
    return rows


def args(rng):
    src = SOURCE
    for _ in range(rng.choice([0, 0, 0, 1, 1, 2])):
        old, new = rng.choice(SRC_MUT)
        if "goto entered" in new:
            src = src.replace('        cleared.bits = 0;', '        entered: cleared.bits = 0;')
        src = src.replace(old, new, 1)
    return [src, "f" if rng.random() < .97 else "g", [tuple(r) for r in mutate_rows(rng, ROWS)], rng.choice(HEADERS), rng.choice([65536] * 9 + [30, 400])]


FUNCTIONS = {"natural_pointer_spill.variants": args}
WRAPPERS = {"natural_pointer_spill.variants": lambda s, n, r, h, m: _m.variants(s, n, r, h, m)}
