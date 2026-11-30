"""Generators for native_setup_call_zeros (tests/module_diff.py): the module test's source and rows, mutated so each guard fires or not."""
from .common import test_constants

C = test_constants("native_setup_call_zeros")
SOURCE = C["SOURCE"]
ROWS = [(' ', 'move $s7, $zero', 'move $s7, $zero'), (' ', 'jal reset', 'jal reset'), ('r', 'move $a1, $zero', 'move $a1, $s7'),
        (' ', 'jal reset', 'jal reset'), ('r', 'move $a1, $zero', 'move $a1, $s7')]
SRC_MUT = [
    ('cleared.bits = 0;', 'cleared.bits = 1;'), ('cleared.bits = 0;', '(cleared.number) = 0.5f;'), ('draw(y);', 'draw(&cleared);'),
    ('prepare(actor);', 'prepare(actor, mutate(cleared.number));'), ('prepare(actor);', 'prepare(actor); cleared.number++;'),
    ('    cleared.bits = (unsigned int)actor', '    if (first)\n    cleared.bits = (unsigned int)actor'),
    ('if (!actor) return;', 'if (!actor) goto skip;'), ('draw(y);', 'skip: draw(y);'), ('reset(actor, (int) cleared.bits);', 'reset(actor, (s32) cleared.bits);'),
    ('reset(actor, (int) cleared.bits);', 'reset(actor, (int) other.bits);'), ('void reset(void *, int);', 'void reset(void *, long);'),
    ('void reset(void *, int);', 'void reset(void *p, int v);'), ('void reset(void *, int);\n', ''), ('void f(void *actor)', 'void f(int actor)'),
    ('unsigned int bits', 'unsigned int bitz'), ('float number', 'double number'), ('(unsigned int)actor & ~(unsigned int)actor', '(unsigned int)actor'),
    ('float y;', 'float y; int reset2;'), ('        cleared.bits = 0;\n', '        cleared.bits = 0;\n        switch (a) { case 1: x(); }\n'),
    ('        draw(y);', '        label: draw(y); goto label;'), ('if (second)', 'if (second) { goto q; } if (third2)'), ('draw(y);', 'q: draw(y);'),
    ('reset(actor, 1);', 'reset(actor, (int) cleared.bits);'), ('{\n        prepare', 'phase:\n    {\n        prepare'),
    ('cleared.bits = (cleared.bits >> 16) << 16;\n', ''), ('y = cleared.number;', 'y = cleared.bits;'), ('if (first) reset', 'if (first) other(cleared.number); reset'),
]
HEADERS = [""] * 12 + ["#define reset(x,y) store(x,y)", "#define mutate(x) ((x) = 1)", "typedef int u32;", "typedef unsigned int u32;", "typedef unsigned  int   u32;", "#define cleared c2", "#define actor a2"]
EXTRA = [(' ', 'move $s6, $zero', 'move $s6, $zero'), (' ', 'jal other', 'jal other'), ('r', 'move $a1, $zero', 'move $a1, $fp')]


def mutate_rows(rng, rows):
    rows = list(rows)
    for _ in range(rng.choice([0, 0, 0, 1, 1, 2])):
        k, i = rng.random(), rng.randrange(len(rows))
        mark, left, right = rows[i]
        if k < .2:
            del rows[i]
        elif k < .35:
            rows[i] = (mark, left, right.replace("$s7", "$s6"))
        elif k < .45:
            rows[i] = (mark, left, right.replace("$s7", "$fp"))
        elif k < .55:
            rows[i] = (mark, left.replace("reset", "reset2"), right)
        elif k < .65:
            rows = rows[rng.randrange(len(rows)):] if rng.random() < .5 else rows[:rng.randrange(len(rows)) + 1]
        elif k < .8:
            rows[i:i] = [rows[i]]
        elif k < .9:
            rows += EXTRA
        else:
            rows[i], rows[(i + 1) % len(rows)] = rows[(i + 1) % len(rows)], rows[i]
        if not rows:
            rows = list(ROWS)
    return rows


def args(rng):
    src = SOURCE
    for _ in range(rng.choice([0, 0, 0, 1, 1, 2])):
        old, new = rng.choice(SRC_MUT)
        src = src.replace(old, new, 1)
    out = [src, "f" if rng.random() < .97 else "g", [tuple(r) for r in mutate_rows(rng, ROWS)]]
    if rng.random() < .8:
        out += [rng.choice(HEADERS), rng.choice([65536] * 9 + [20, 400])]
    return out


FUNCTIONS = {"native_setup_call_zeros.variants": args}
