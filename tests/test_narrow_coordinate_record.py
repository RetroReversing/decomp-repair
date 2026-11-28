from decomprepair import registry
from decomprepair.narrow_coordinate_record import variants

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
    { u32 __repair_coordinate_record_offset, __repair_coordinate_record_index;
      __repair_coordinate_record_index = arg1 & 0xFFFF;
      do { __repair_coordinate_record_offset = __repair_coordinate_record_index * sizeof(Obj); } while (0);
      { u32 __repair_coord_offset, __repair_coord_base; u16 *__repair_coord_x, *__repair_coord_y;
        __repair_coord_offset = (u32)ME.index * 4; __repair_coord_base = (u32)coords;
        do { __repair_coord_y = (u16 *)(__repair_coord_base + __repair_coord_offset); } while (0); __repair_coord_x = (u16 *)(__repair_coord_offset + __repair_coord_base);
        draw(*__repair_coord_x, __repair_coord_y[1], __repair_coordinate_record_offset); } }
    if (arg1) { n = arg1 + 1; show(n); }
}
'''


def test_combines_narrow_mask_and_real_address_reuse():
    result = variants(SOURCE, 'f', HEADER, FLAGS)
    assert len(result) == 1
    family, child = result[0]
    assert family == 'narrow_coordinate_record'
    assert 'u16 __repair_coordinate_record_index; __repair_coordinate_record_index = arg1;' in child
    assert '__repair_coordinate_record_offset = (u32)__repair_coordinate_record_index * sizeof(Obj)' in child
    assert 'do { n = (s32)(__repair_coord_offset + __repair_coord_base); } while (0);' in child
    assert 'draw(*(u16 *)n, __repair_coord_y[1], __repair_coordinate_record_offset);' in child
    assert any(x.module.endswith('narrow_coordinate_record') for x in registry.declared())


def test_refuses_extra_index_uses_and_unproven_abi():
    assert not variants(SOURCE, 'f', HEADER, '-mgp64')
    assert not variants(SOURCE.replace('draw(*__repair_coord_x,', 'draw(__repair_coordinate_record_index, *__repair_coord_x,'), 'f', HEADER, FLAGS)
    assert not variants(SOURCE.replace('show(n);', 'show(&n);'), 'f', HEADER, FLAGS)
