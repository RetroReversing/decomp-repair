"""Generators for shared_reset_rebalance (tests/module_diff.py): the module test's source and rows, mutated so each guard fires or not."""
from .common import test_constants

C = test_constants("shared_reset_rebalance")
SOURCE = C["SOURCE"]
ROWS = [(' ', 'jal prepare', 'jal prepare'), ('r', 'move $s6, $s7', 'move $s5, $zero'),
        *[(' ', 'jal state', 'jal state'), ('r', 'move $a1, $zero', 'move $a1, $s7')] * 4,
        ('r', 'sw $s7, %lo(heading)($at)', 'sw $zero, %lo(heading)($at)'), ('r', 'sw $s7, 0x5c($sp)', 'sw $zero, 0x5c($sp)')]
SRC_MUT = [
    ('cleared.bits = 0;', 'cleared.bits = 7;'), ('float z;', 'volatile float z;'), ('int state(void *, int);', 'int state(void *, ...);'),
    ('    cleared.bits', '    use(&cleared);\n    cleared.bits'), ('    cleared.bits', '    use(&y);\n    cleared.bits'),
    ('    cleared.bits', '    if (guard) goto inner;\n    cleared.bits'), ('        cleared.bits = 0;', '        inner: cleared.bits = 0;'),
    ('        draw(p, cleared.number);', '        ((int) cleared.bits) = 3;'), ('extern float heading;\n', ''), ('extern float heading;', 'extern double heading;'),
    ('float x = 0.0f;', 'float x = 1.0f;'), ('        y = 0.0f;\n', ''), ('        heading = 0.0f;\n        frame.speed = 0.0f;', '        frame.speed = 0.0f;\n        heading = 0.0f;'),
    ('        state(p, (int) cleared.bits);\n', '', ), ('        state(p, (int) cleared.bits);\n', '        state(p, (int) cleared.bits);\n'), ('(int) cleared.bits', '(s32) cleared.bits'),
    ('void f(void *p)', 'void f(int p)'), ('float y;', 'float y2;'), ('float z;\n', 'float z;\n    float z;\n'), ('frame.speed = cleared.number;', 'frame.speed = 0.0f;'),
    ('        z = cleared.number;', '        z = 0.0f;'), ('unsigned int bits', 'u32 bits'), ('        prepare(p);', '        prepare(p); frame.speed = 0.0f;'),
    ('        cleared.bits = 0;', '        if (p) {}\n        cleared.bits = 0;'), ('state(p, (int)', 'state(q, (int)'), ('    float y;', '    float y; float w;'),
    ('int state(void *, int);', 'int state(void *, int);\nint state(void *, long);'), ('prepare(p);', 'prepare(p); ++cleared.bits;'),
]
HEADERS = [""] * 12 + ["#define state(a, b) go(a, b)", "typedef int f32;", "typedef float f32;", "extern float heading;", "#define heading hd", "#define prepare pr"]


def mutate_rows(rng, rows):
    rows = list(rows)
    for _ in range(rng.choice([0, 0, 0, 1, 1, 2])):
        k, i = rng.random(), rng.randrange(len(rows))
        mark, left, right = rows[i]
        if k < .2:
            del rows[i]
        elif k < .3:
            rows[i] = (mark, left.replace("$s7", "$s6"), right)
        elif k < .4:
            rows[i] = (mark, left, right.replace("$s7", "$s6"))
        elif k < .5:
            rows[i] = (mark, left.replace("heading", "other"), right)
        elif k < .6:
            rows[i] = (mark, left, right.replace("0x5c", "0x60"))
        elif k < .7:
            rows = rows[rng.randrange(len(rows)):] if rng.random() < .5 else rows[:rng.randrange(len(rows)) + 1]
        elif k < .85:
            rows[i:i] = [rows[i]]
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


FUNCTIONS = {"shared_reset_rebalance.variants": args}
