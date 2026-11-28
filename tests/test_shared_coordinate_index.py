from decomprepair import registry
from decomprepair.shared_coordinate_index import variants

HEADER = 'typedef unsigned char u8; typedef unsigned short u16; typedef unsigned int u32; typedef signed int s32;'
FLAGS = '-G0 -mips3 -mgp32 -mfp32 -O1'
SOURCE = '''
typedef struct { u8 index; } Obj;
extern Obj objects[];
#define OBJ objects
#define ME OBJ[arg1 & 0xFFFF]
s32 width(u16 *, s32);
static void helper(void) {}
void f(s32 arg1) {
    s32 n;
    if (arg1) {
      { u32 __repair_coord_offset, __repair_coord_base; u16 *__repair_coord_y;
        __repair_coord_offset = (u32)ME.index * 4; __repair_coord_base = (u32)coords;
        do { n = (s32)(__repair_coord_offset + __repair_coord_base); } while (0);
        __repair_coord_y = (u16 *)(__repair_coord_base + __repair_coord_offset);
        draw(*(u16 *)n, __repair_coord_y[1]); }
    }
    if (arg1) {
      draw_text(arg1, width(label, 15), coords[(n = ME.index, n)][1] + y, color, label);
    } else {
      { u32 __repair_coord_offset_2, __repair_coord_base_2; u16 *__repair_coord_y_2;
        __repair_coord_offset_2 = (u32)ME.index * 4; __repair_coord_base_2 = (u32)coords;
        do { n = (s32)(__repair_coord_offset_2 + __repair_coord_base_2); } while (0);
        __repair_coord_y_2 = (u16 *)(__repair_coord_base_2 + __repair_coord_offset_2);
        draw(*(u16 *)n, __repair_coord_y_2[1]); }
    }
}
'''


def test_combines_real_masked_index_and_coordinate_temporaries():
    result = variants(SOURCE, 'f', HEADER, FLAGS)
    assert len(result) == 1
    family, child = result[0]
    assert family == 'shared_coordinate_index'
    assert '__repair_shared_y = (u16 *)(arg1 & 0xffff)' in child
    assert 'OBJ[(u32)__repair_shared_y].index' in child
    assert child.count('__repair_shared_base = (u32)coords') == 2
    assert 'draw(*(u16 *)n, __repair_shared_y[1])' in child
    assert any(x.module.endswith('shared_coordinate_index') for x in registry.declared())


def test_refuses_unsafe_shapes():
    assert not variants(SOURCE, 'f', HEADER, '-mgp64')
    assert not variants(SOURCE.replace('s32 n;', 'volatile s32 n;'), 'f', HEADER, FLAGS)
    assert not variants(SOURCE.replace('draw(*(u16 *)n, __repair_coord_y[1]);', 'draw(&__repair_coord_y, __repair_coord_y[1]);'), 'f', HEADER, FLAGS)
    assert not variants(SOURCE.replace(' + y, color,', ' + side_effect(), color,'), 'f', HEADER, FLAGS)
    assert not variants(SOURCE.replace('width(label, 15)', 'width(change(), 15)'), 'f', HEADER, FLAGS)
    assert not variants(SOURCE.replace('#define ME OBJ[arg1 & 0xFFFF]', '#define ME OBJ[arg1++]'), 'f', HEADER, FLAGS)
