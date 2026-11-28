from decomprepair import registry
from decomprepair.reuse_measured_index import variants

HEADER = 'typedef unsigned char u8; typedef unsigned short u16; typedef unsigned int u32; typedef signed int s32;'
FLAGS = '-G0 -mips3 -mgp32 -mfp32 -O1'
SOURCE = '''
typedef struct { u8 index; } Obj;
extern Obj objects[];
extern u16 coords[][2];
extern u16 *texts[];
s32 measure(u16 *, s32);
#define OBJ objects
#define ME OBJ[arg1 & 0xFFFF]
static void helper(void) {}
void f(s32 arg1, s32 y) {
    s32 n;
    draw(arg1, measure(texts[0], 15), coords[ME.index][1] + y, texts[0]);
    if (y) {
        n = y + 1;
        show(n);
    }
}
'''


def test_reuses_scalar_after_width_and_before_its_definite_reset():
    result = variants(SOURCE, 'f', HEADER, FLAGS)
    assert len(result) == 1
    family, child = result[0]
    assert family == 'reuse_measured_index'
    assert 'measure(texts[0], 15), coords[(n = ME.index, n)][1]' in child
    assert child.index('n = ME.index') < child.index('n = y + 1')
    assert any(x.module.endswith('reuse_measured_index') for x in registry.declared())


def test_refuses_live_or_escaping_local_and_effectful_arguments():
    assert not variants(SOURCE, 'f', HEADER, '-mgp64')
    assert not variants(SOURCE.replace('if (y) {', 'show(n); if (y) {'), 'f', HEADER, FLAGS)
    assert not variants(SOURCE.replace('n = y + 1;', 'n = n + 1;'), 'f', HEADER, FLAGS)
    assert not variants(SOURCE.replace('show(n);', 'switch (y) { case 1: show(n); }'), 'f', HEADER, FLAGS)
    assert not variants(SOURCE.replace('show(n);', 'show(&n);'), 'f', HEADER, FLAGS)
    assert not variants(SOURCE.replace('show(n);', 'show(&(n));'), 'f', HEADER, FLAGS)
    assert not variants(SOURCE.replace('    s32 n;', '    if (y) { s32 n; }'), 'f', HEADER, FLAGS)
    assert not variants(SOURCE.replace('texts[0]);', 'effect());'), 'f', HEADER, FLAGS)
    assert not variants(SOURCE.replace('u8 index;', 'volatile u8 index;'), 'f', HEADER, FLAGS)


def test_refuses_to_change_a_value_used_on_a_loop_back_edge():
    looped = SOURCE.replace('    draw(', '    while (y) { show(n); draw(').replace('coords[ME.index][1] + y, texts[0]);', 'coords[ME.index][1] + y, texts[0]); }')
    assert not variants(looped, 'f', HEADER, FLAGS)
