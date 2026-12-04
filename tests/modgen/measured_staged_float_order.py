"""Generators for measured_staged_float_order (tests/module_diff.py): the module's own sources and measured rows, mutated."""
import random

from decomprepair.measured_staged_float_order import variants

from . import common

SOURCE = """
static inline float sum_field(float *address, float delta) { return *address + delta; }
void f(void *base) {
    float a;
    float b;
    float c;
    float x;
    float y;
    float z;
    x = 1.0f;
    y = 2.0f;
    z = 3.0f;
    a = sum_field((float *) (((char *) base) + 0x4), x);
    b = sum_field((float *) (((char *) base) + 0x8), y);
    c = sum_field((float *) (((char *) base) + 0xC), z);
    *((float *) (((char *) base) + 0x4)) = a;
    *((float *) (((char *) base) + 0x8)) = b;
    *((float *) (((char *) base) + 0xC)) = c;
}
"""
ROWS = [['i', 'swc1 $f4, 0xc($s2)', 'swc1 $f4, 0x8($s2)']]
GLOBAL_SOURCE = """
extern float bias;
static inline float sum_field(float *address, float delta) { return *address + delta; }
void f(void *base, float x, float y, float z) {
    union { unsigned int bits; float number; } delta;
    float a;
    float b;
    float c;
    float d;
    float e;
    float f;
    delta.bits = 0;
    a = sum_field((float *) (((char *) base) + 0x4), x);
    b = sum_field((float *) (((char *) base) + 0x8), y);
    c = sum_field((float *) (((char *) base) + 0xC), bias);
    d = sum_field((float *) (((char *) base) + 0x10), z);
    e = sum_field((float *) (((char *) base) + 0x14), y);
    f = sum_field((float *) (((char *) base) + 0x18), delta.number);
    *((float *) (((char *) base) + 0xC)) = c;
    *((float *) (((char *) base) + 0x8)) = b;
    *((float *) (((char *) base) + 0x4)) = a;
    *((float *) (((char *) base) + 0x10)) = d;
    *((float *) (((char *) base) + 0x14)) = e;
    *((float *) (((char *) base) + 0x18)) = f;
}
"""
GLOBAL_ROWS = [
    ['i', 'lwc1 $f6, 0xc($s2)', 'lwc1 $f2, %lo(bias)($at)'],
    ['i', 'lwc1 $f2, %lo(bias)($at)', 'lwc1 $f6, 0xc($s2)'],
    ['i', 'swc1 $f4, 0x4($s2)', 'swc1 $f4, 0xc($s2)'],
    [' ', 'swc1 $f8, 0x8($s2)', 'swc1 $f8, 0x8($s2)'],
    ['i', 'swc1 $f6, 0xc($s2)', 'swc1 $f6, 0x4($s2)'],
    [' ', 'swc1 $f4, 0x10($s2)', 'swc1 $f4, 0x10($s2)'],
    [' ', 'swc1 $f4, 0x14($s2)', 'swc1 $f4, 0x14($s2)'],
    [' ', 'swc1 $f4, 0x18($s2)', 'swc1 $f4, 0x18($s2)'],
]


def mixed_stack_source():
    return GLOBAL_SOURCE.replace('float y, float z)', 'float y)').replace('    float a;', """    struct {
        volatile float speed;
    } frame;
    float z;
    float a;""").replace('    delta.bits = 0;', """    z = 1.0f;
    frame.speed = 0.0f;
    delta.bits = 0;""").replace(
        'c = sum_field((float *) (((char *) base) + 0xC), bias);',
        'c = (float) ((*(float *) (((char *) base) + 0xC)) + bias);',
    ).replace('sum_field((float *) (((char *) base) + 0x14), y)',
              'sum_field((float *) (((char *) base) + 0x14), frame.speed)')


def split_source():
    source = mixed_stack_source()
    for local, offset, delta in zip('abcdef', ('4', '8', 'C', '10', '14', '18'), ('x', 'y', 'bias', 'z', 'frame.speed', 'delta.number')):
        start = source.index(f'    {local} = ')
        end = source.index(';\n', start) + 2
        source = source[:start] + (
            f'    {local} = *(float *) (((char *) base) + 0x{offset});\n'
            f'    {local} = (float) ({local} + {delta});\n'
        ) + source[end:]
    return source


STACK_ROWS = [
    ['i', 'lwc1 $f6, 0x10($s2)', 'lwc1 $f2, 0x3c($sp)'],
    [' ', 'add.s $f8, $f8, $f16', 'add.s $f8, $f8, $f16'],
    ['i', 'lwc1 $f16, 0x3c($sp)', 'lwc1 $f6, 0x10($s2)'],
    *GLOBAL_ROWS[2:],
]
CASES = [(SOURCE, ROWS), (GLOBAL_SOURCE, GLOBAL_ROWS), (GLOBAL_SOURCE, GLOBAL_ROWS[:-1]), (mixed_stack_source(), STACK_ROWS), (split_source(), GLOBAL_ROWS[2:]),
         (GLOBAL_SOURCE.replace('float number;', 'volatile float number;'), GLOBAL_ROWS)]
SRC_EDITS = [("+ 0xC", "+ 0x8"), ("float y;", "volatile float y;"), ("void *base", "void *volatile base"), ("return *address + delta;", "return next() + *address + delta;"),
             ("extern float bias;", "extern volatile float bias;"), ("delta.bits = 0;", "use(&a);\n    delta.bits = 0;"), ("float number;", "volatile float number;"),
             ("float z;", "volatile float z;"), ("float d;", "volatile float d;"), ("e = sum_field", "use(&e);\n    e = sum_field"), ("e = sum_field", "base = changed;\n    e = sum_field"),
             ("volatile float speed;", "float speed;"), ("float d;", "float d;\n    float d;"), ("0x4)", "0x5)"), ("0x10)", "0x11)"), ("sum_field", "other_field"),
             ("float *address, float delta", "float *address, float delta, int k"), ("static inline", "inline static"), ("float", "f32"), ("#define", "#define bias 1"),
             ("void f(", "void f2("), ("f(void *base", "f(char *base"), ("f(void *base", "f(float *base"), ("0xC", "0xc"), ("a = sum", "a = sum"), ("(float *) (", "(f32 *) (")]
ROW_EDITS = [("0xc(", "0x8("), ("$s2", "$s3"), ("0x4(", "0x5("), ("$f4", "$f5"), ("0x3c($sp)", "0x40($sp)"), ("lwc1 $f6", "lwc1 $f7"), ("%lo(bias)", "%lo(other)"), ("0x10", "0x14"),
             ("0x14($s2)", "0x10($s2)"), ("$sp", "$s2"), ("swc1 $f4, 0x8($s2)", "swc1 $f4, 0xc($s2)")]
HEADERS = ["", "", "", "", "", "", "#define f32 float", "typedef double f32;", "#pragma STDC FENV_ACCESS ON", "extern float bias;", "extern volatile float bias;"]


def args(rng):
    source, rows = rng.choice(CASES)
    source = common.mutate(rng, source, SRC_EDITS)
    rows = [[common.mutate(rng, x, ROW_EDITS, rounds=(0, 0, 0, 0, 1)) if x else x for x in r] for r in rows]
    if rng.random() < .08:
        rows = [r for r in rows if rng.random() < .9]
    if rng.random() < .04:
        rng.shuffle(rows)
    if rng.random() < .03:
        rows = rows[1:]
    return [source, rng.choice(["f"] * 9 + ["g"]), rows, rng.choice(HEADERS)]


FUNCTIONS = {"measured_staged_float_order.variants": args}
