from decomprepair import registry
from decomprepair.coordinate_object_offset import variants

HEADER = 'typedef unsigned char u8; typedef unsigned short u16; typedef unsigned int u32; typedef signed int s32;'
FLAGS = '-G0 -mips3 -mgp32 -mfp32 -O1'
SOURCE = '''
typedef struct { u8 index; u8 rest[99]; } Obj;
extern Obj objects[];
#define OBJ objects
#define ME OBJ[arg1 & 0xFFFF]
static void helper(void) {}
void f(s32 arg1) {
    { u32 __repair_coord_offset, __repair_coord_base; u16 *px, *py;
      __repair_coord_offset = (u32)ME.index * 4;
      __repair_coord_base = (u32)coords;
      do { px = (u16 *)(__repair_coord_offset + __repair_coord_base); } while (0);
      py = (u16 *)(__repair_coord_base + __repair_coord_offset);
      draw(*px, py[1]); }
    color();
    sprite(table[ME.index], table[ME.index]);
}
'''


def test_retains_offset_but_reloads_field_after_calls():
    children = variants(SOURCE, 'f', HEADER, FLAGS)
    assert len(children) == 1
    family, child = children[0]
    assert family == 'coordinate_object_offset'
    assert '__repair_object_offset = (arg1 & 0xFFFF) * sizeof(Obj)' in child
    assert child.count('((Obj *)((u8 *)objects + __repair_object_offset))->index') == 3
    assert child.index('color();') < child.rindex('->index')
    assert any(x.module.endswith('coordinate_object_offset') for x in registry.declared())


def test_declines_mutable_index_or_unproven_object():
    assert not variants(SOURCE, 'f', HEADER, '-mgp64')
    assert not variants(SOURCE.replace('color();', 'color(&arg1);'), 'f', HEADER, FLAGS)
    assert not variants(SOURCE.replace('color();', 'arg1++; color();'), 'f', HEADER, FLAGS)
    assert not variants(SOURCE.replace('u8 index;', 'volatile u8 index;'), 'f', HEADER, FLAGS)
    assert not variants(SOURCE.replace('OBJ[arg1 & 0xFFFF]', 'OBJ[arg1++]'), 'f', HEADER, FLAGS)
    assert not variants(SOURCE.replace('sprite(table[ME.index], table[ME.index]);', 'sprite(table[ME.index]);'), 'f', HEADER, FLAGS)
