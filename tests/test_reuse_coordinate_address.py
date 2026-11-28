from decomprepair import registry
from decomprepair.reuse_coordinate_address import variants

HEADER = 'typedef unsigned char u8; typedef unsigned short u16; typedef unsigned int u32; typedef signed int s32;'
FLAGS = '-G0 -mips3 -mgp32 -mfp32 -O1'
SOURCE = '''
typedef struct { u8 index; } Obj;
extern Obj objects[];
#define OBJ objects
#define ME OBJ[arg1 & 0xFFFF]
static void helper(void) {}
void f(s32 arg1) {
    s32 n;
    { u32 __repair_coord_offset, __repair_coord_base; u16 *__repair_coord_x, *__repair_coord_y;
      __repair_coord_offset = (u32)ME.index * 4; __repair_coord_base = (u32)coords;
      do { __repair_coord_y = (u16 *)(__repair_coord_base + __repair_coord_offset); } while (0); __repair_coord_x = (u16 *)(__repair_coord_offset + __repair_coord_base);
      draw(*__repair_coord_x, __repair_coord_y[1]); }
    draw((n = ME.index, n));
    if (arg1) { n = arg1 + 1; show(n); }
}
'''


def test_reuses_dead_scalar_for_real_pointer_and_preserves_next_reset():
    result = variants(SOURCE, 'f', HEADER, FLAGS)
    assert len(result) == 1
    family, child = result[0]
    assert family == 'reuse_coordinate_address'
    assert 'do { n = (s32)(__repair_coord_offset + __repair_coord_base); } while (0);' in child
    assert 'draw(*(u16 *)n, __repair_coord_y[1]);' in child
    assert 'draw((n = ME.index, n));' in child
    assert any(x.module.endswith('reuse_coordinate_address') for x in registry.declared())


def test_refuses_live_escaped_or_non32_bit_local():
    assert not variants(SOURCE, 'f', HEADER, '-mgp64')
    assert not variants(SOURCE.replace('draw((n = ME.index, n));', 'draw(n);'), 'f', HEADER, FLAGS)
    assert not variants(SOURCE.replace('show(n);', 'show(&(n));'), 'f', HEADER, FLAGS)
    assert not variants(SOURCE.replace('n = arg1 + 1;', 'n = n + 1;'), 'f', HEADER, FLAGS)
    assert not variants(SOURCE.replace('draw(*__repair_coord_x,', 'draw(*__repair_coord_x + n,'), 'f', HEADER, FLAGS)
