from decomprepair import registry
from decomprepair.coordinate_record_index import variants

HEADER = 'typedef unsigned char u8; typedef unsigned short u16; typedef unsigned int u32; typedef signed int s32;'
FLAGS = '-G0 -mips3 -mgp32 -mfp32 -O1'
SOURCE = '''
typedef struct { u8 index; u8 rest[99]; } Obj;
typedef struct { u16 x; u16 y; } XY;
extern Obj objects[];
extern u16 coords[][2];
extern u16 table[];
#define OBJ objects
#define ME OBJ[arg1 & 0xFFFF]
static inline XY *pos(s32 i) { return &((XY *) coords)[i]; }
void f(s32 arg1, s32 x, s32 y) {
    draw(pos(ME.index)->x + x, pos(ME.index)->y + y, table[ME.index]);
}
'''


def test_combines_record_and_paired_coordinate_shapes():
    result = variants(SOURCE, 'f', HEADER, FLAGS)
    assert len(result) == 1
    family, child = result[0]
    assert family == 'coordinate_record_index'
    assert '__repair_coordinate_record_index = arg1 & 0xFFFF;' in child
    assert '__repair_coordinate_record_offset = __repair_coordinate_record_index * sizeof(Obj);' in child
    assert child.count('((Obj *)((u8 *)objects + __repair_coordinate_record_offset))->index') == 2
    assert 'do { __repair_coord_y = (u16 *)(__repair_coord_base + __repair_coord_offset); } while (0);' in child
    assert any(x.module.endswith('coordinate_record_index') for x in registry.declared())


def test_rejects_effects_or_ambiguous_record():
    assert not variants(SOURCE, 'f', HEADER, '-mgp64')
    assert not variants(SOURCE.replace('u8 index;', 'volatile u8 index;'), 'f', HEADER, FLAGS)
    assert not variants(SOURCE.replace('OBJ[arg1 & 0xFFFF]', 'OBJ[arg1++]'), 'f', HEADER, FLAGS)
    assert not variants(SOURCE.replace('table[ME.index]', 'effect()'), 'f', HEADER, FLAGS)
    assert not variants(SOURCE.replace('void f(', 'void f(').replace('    draw(', '    arg1++;\n    draw('), 'f', HEADER, FLAGS)
