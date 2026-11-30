"""Generators for native_float_spill (tests/module_diff.py): the module's own source and measured rows (and the setup-copy
candidate it produces), mutated so each guard fires or not."""
from decomprepair import native_float_spill as repair

from . import common

FIELDS = (
    ('x', 'x_value', 0x4), ('y', 'y_value', 0x8), ('heading', 'heading_value', 0x10),
    ('frame.speed', 'speed_value', 0x14), ('z', 'z_value', 0xC), ('cleared.number', 'roll_value', 0x18),
)
SOURCE = """
extern float heading;
void f(void *p) {
    void *path;
    union { unsigned int bits; float number; } cleared;
    struct {
        int vector[3];
        unsigned int unused[2];
        volatile float speed;
    } frame;
    float y;
    float z;
    float x_value;
    float y_value;
    float z_value;
    float heading_value;
    float speed_value;
    float roll_value;
    path = *((void **) (((char *) p) + 0x2c));
    if (path) enter(path);
    {
        float x;
        cleared.bits = (unsigned int)p & ~(unsigned int)p;
        prepare((frame.speed = cleared.number, heading = cleared.number, p));
        x = 0.0f;
        y = cleared.number;
        z = 0.0f;
        if (first) {
            frame.speed = 0.0f;
            reset(p);
            *((float *) (((char *) p) + 0x14)) = frame.speed;
        }
        if (second) {
            cleared.bits = (unsigned int)p & ~(unsigned int)p;
            heading = cleared.number;
            frame.speed = cleared.number;
        }
        if (third) {
            frame.speed = 0.0f;
            reset(p);
            *((float *) (((char *) p) + 0x14)) = frame.speed;
        }
        refresh(p);
""" + ''.join(
    f'        {local} = *(float *) (((char *) p) + 0x{offset:x});\n'
    f'        {local} = (float) ({local} + {delta});\n'
    for delta, local, offset in FIELDS
) + ''.join(
    f'        *((float *) (((char *) p) + 0x{offset:x})) = {local};\n' for _, local, offset in FIELDS
) + """
    }
}
"""
ROWS = [
    (' ', 'lw $t0, 0x2c($s2)', 'lw $t0, 0x2c($s2)'),
    (' ', 'sw $t0, 0x58($sp)', 'sw $t0, 0x58($sp)'),
    *[('r', 'lwc1 $f16, 0x50($sp)', 'lwc1 $f0, 0x50($sp)'),
      ('r', 'swc1 $f16, 0x14($s2)', 'swc1 $f0, 0x14($s2)')] * 2,
    (' ', 'sw $s7, %lo(heading)($at)', 'sw $s7, %lo(heading)($at)'),
    (' ', 'sw $s7, 0x50($sp)', 'sw $s7, 0x50($sp)'),
]
SETUP_ROWS = [
    (' ', 'move $s7, $zero', 'move $s7, $zero'),
    ('r', 'move $a0, $s2', 'move $s5, $zero'),
    (' ', 'sw $s7, 0x50($sp)', 'sw $s7, 0x50($sp)'),
    (' ', 'lui $at, %hi(heading)', 'lui $at, %hi(heading)'),
    ('r', 'sw $s7, %lo(heading)($at)', 'sw $s5, %lo(heading)($at)'),
    (' ', 'jal prepare', 'jal prepare'),
    ('r', 'move $s6, $s7', 'move $a0, $s2'),
    (' ', 'lui $v0, %hi(first)', 'lui $v0, %hi(first)'),
    (' ', 'lbu $v0, %lo(first)($v0)', 'lbu $v0, %lo(first)($v0)'),
    ('r', 'move $fp, $s7', 'move $s6, $s5'),
    (' ', 'lwc1 $f16, 0x50($sp)', 'lwc1 $f16, 0x50($sp)'),
    (' ', 'lwc1 $f16, 0x50($sp)', 'lwc1 $f16, 0x50($sp)'),
]
CANDIDATE = repair.variants(SOURCE, 'f', ROWS)[1][1]

SRC_EDITS = [
    ('refresh(p);', 'refresh(&frame);'), ('refresh(p);', 'refresh(&frame.speed);'), ('refresh(p);', 'refresh(&frame.unused[0]);'),
    ('extern float heading;', 'extern volatile float heading;'), ('extern float heading;', 'extern float heading;\nextern float heading2;'),
    ('refresh(p);', 'refresh(p, sizeof(frame));'), ('0x14)) = frame.speed;', '0x1c)) = frame.speed;'), ('float y;', 'volatile float y;'),
    ('float y;', 'float y;\n    float w;'), ('prepare(p);', 'prepare(p, &cleared);'), ('if (first)', 'cleared.bits = 1;\n        if (first)'),
    ('refresh(p);', 'refresh(p, &y);'), ('void f(void *p)', 'void f(int p)'), ('void f(void *p)', 'void f(int a, void *p)'), ('unsigned int unused[2];', 'unsigned int unused[3];'),
    ('unsigned int unused[2];', 'unsigned int unused[2];\n        int tail;'), ('volatile float speed;', 'volatile int speed;'), ('x = 0.0f;', 'x = 1.0f;'),
    ('y = cleared.number;', 'y = cleared.bits;'), ('z = 0.0f;', 'z = 1.0f;'), ('void *path;', 'void *path;\n    void *path2;'), ('0x2c', '0x30'),
    ('if (path) enter(path);', 'enter(path);\n    {\n        int k;\n    }'), ('{\n        float x;', '{\n        float x;\n        float q;'), ('f32', 'f32'),
    ('heading = cleared.number;\n            frame.speed', 'heading = cleared.number;\n            frame.speed'), ('frame.speed = 0.0f;', 'frame.speed = 1.0f;'),
    ('(float) (heading + heading_value)', 'x'), ('(float) (frame.speed + speed_value)', '(float) (speed + speed_value)'), ('(float) (z + z_value)', '(float) (z - z_value)'),
    ('speed_value = *(float *) (((char *) p) + 0x14);', 'speed_value = *(float *) (((char *) p) + 0x15);'), ('0x18)) = roll_value;', '0x1a)) = roll_value;'),
    ('cleared.bits = (unsigned int)p & ~(unsigned int)p;\n        prepare', 'cleared.bits = (unsigned int)p & ~(unsigned int)q;\n        prepare'),
    ('f(void', 'g(void'), ('struct {', 'struct tag {'), ('} frame;', '} frame, frame2;'), ('(unsigned int)p', '(u32)p'), ('float number', 'f32 number'),
    ('volatile float speed', 'volatile f32 speed'), ('speed_delta', 'speed_delta_'),
]
ROW_EDITS = [
    ('$f16', '$f17'), ('0x50($sp)', '0x54($sp)'), ('$f0, 0x50', '$f16, 0x50'), ('swc1 $f16, 0x14($s2)', 'swc1 $f16, 0x14($sp)'), ('swc1 $f0', 'swc1 $f2'),
    ('0x14($s2)', '0x18($s2)'), ('lw $t0, 0x2c($s2)', 'lw $t0, 0x30($s2)'), ('sw $t0, 0x58($sp)', 'sw $t1, 0x58($sp)'), ('%lo(heading)', '%lo(other)'),
    ('$s7', '$s6'), ('jal prepare', 'jal other'), ('move $s6, $s7', 'move $s5, $s7'), ('move $fp, $s7', 'move $s7, $s7'), ('move $s7, $zero', 'move $s7, $s1'),
    ('lbu $v0', 'lhu $v0'), ('move $a0, $s2', 'move $s5, $s5'),
]
HEADERS = ["", "", "", "", "", "", "", "#define cleared other", "#define f32 double", "#pragma STDC FENV_ACCESS ON", "typedef float f32;", "typedef double f32;",
           "typedef unsigned int u32;", "typedef int u32;", "#include <a.h>", "float heading;"]
LIMITS = [65536] * 9 + [300, 20, 2000, 4000]


def mutate_rows(rng, rows):
    rows = [[common.mutate(rng, x, ROW_EDITS, rounds=(0,) * 30 + (1,)) if x else x for x in r] for r in rows]
    k = rng.random()
    if k < .06:
        rows = [r for r in rows if rng.random() < .96]
    elif k < .09:
        rows = rows[1:]
    elif k < .12:
        rows = rows[:-1]
    elif k < .14:
        rng.shuffle(rows)
    elif k < .17:
        rows = rows + rows[-2:]
    return rows


def args(rng):
    r = rng.random()
    base = SOURCE if r < .6 else CANDIDATE
    src = common.mutate(rng, base, SRC_EDITS, rounds=(0, 0, 0, 0, 1, 1, 2))
    rows = ROWS if r < .6 else SETUP_ROWS
    if rng.random() < .1:
        rows = SETUP_ROWS if rows is ROWS else ROWS
    return [src, rng.choice(["f"] * 19 + ["nope"]), mutate_rows(rng, rows), rng.choice(HEADERS), rng.choice(LIMITS)]


def run(source, name, rows, header, max_bytes):
    return repair.variants(source, name, [tuple(r) for r in rows], header=header, max_bytes=max_bytes)


def run_setup(source, name, rows, header, max_bytes):
    return repair.setup_copy_variants(source, name, [tuple(r) for r in rows], header=header, max_bytes=max_bytes)


FUNCTIONS = {"native_float_spill.variants": args, "native_float_spill.setup_copy_variants": args}
WRAPPERS = {"native_float_spill.variants": run, "native_float_spill.setup_copy_variants": run_setup}
