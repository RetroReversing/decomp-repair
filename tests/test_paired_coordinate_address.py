from decomprepair import registry
from decomprepair.paired_coordinate_address import variants

HEADER = 'typedef unsigned char u8; typedef unsigned short u16; typedef unsigned int u32; typedef signed int s32;'
FLAGS = '-G0 -mips3 -mgp32 -mfp32 -O1'
SOURCE = '''
typedef struct { u8 index; } Obj;
typedef struct { u16 x; u16 y; } XY;
extern Obj objects[];
extern u16 coords[][2];
extern u16 *strings[];
#define OBJ objects
#define ME OBJ[arg1 & 0xFFFF]
static inline XY *pos(s32 i) { return &((XY *) coords)[i]; }
void f(s32 arg1, s32 x, s32 y) {
    draw(pos(ME.index)->x + x, pos(ME.index)->y + y, strings[0]);
}
'''


def test_stages_both_real_reads_and_places_index_before_base():
    children = variants(SOURCE, 'f', HEADER, FLAGS)
    assert len(children) == 1
    name, child = children[0]
    assert name == 'paired_coordinate_address'
    assert '__repair_coord_offset = (u32)ME.index * 4; __repair_coord_base = (u32)coords;' in child
    assert 'do { __repair_coord_x = (u16 *)(__repair_coord_offset + __repair_coord_base); } while (0);' in child
    assert 'draw(*__repair_coord_x + x, __repair_coord_y[1] + y, strings[0]);' in child
    assert any(item.module.endswith('paired_coordinate_address') for item in registry.declared())


def test_declines_effects_volatile_and_ambiguous_types():
    assert not variants(SOURCE, 'f', HEADER, '-mgp64')
    assert not variants(SOURCE, 'f', HEADER, FLAGS + ' -DME=other')
    assert not variants(SOURCE.replace('u8 index;', 'volatile u8 index;'), 'f', HEADER, FLAGS)
    assert not variants(SOURCE.replace('strings[0]', 'effect()'), 'f', HEADER, FLAGS)
    assert not variants(SOURCE.replace('OBJ[arg1 & 0xFFFF]', 'OBJ[arg1++]'), 'f', HEADER, FLAGS)
    assert not variants(SOURCE.replace('u16 y;', 's16 y;'), 'f', HEADER, FLAGS)
    assert not variants(SOURCE, 'f', HEADER + '\nextern volatile u16 *strings[];', FLAGS)
    assert not variants(SOURCE, 'f', HEADER + '\nextern volatile Obj objects[];', FLAGS)
    assert not variants(SOURCE, 'f', HEADER + '\nextern volatile u16 coords[][2];', FLAGS)
    assert not variants(SOURCE.replace('    draw(', '    u16 *coords;\n    draw('), 'f', HEADER, FLAGS)
    assert not variants(SOURCE.replace('    draw(', '    u16 other, *coords;\n    draw('), 'f', HEADER, FLAGS)
    assert not variants(SOURCE.replace('    draw(', '    XY *(*pos)(s32);\n    draw('), 'f', HEADER, FLAGS)
    assert not variants(SOURCE.replace('    draw(', '    u16 (*coords)[2];\n    draw('), 'f', HEADER, FLAGS)
    assert not variants(SOURCE.replace('    draw(', '    Obj objects[4];\n    draw('), 'f', HEADER, FLAGS)
    assert not variants(SOURCE, 'f', HEADER + '\n#define index other', FLAGS)
    assert not variants(SOURCE, 'f', HEADER + '\n#define arg1 evil', FLAGS)
    assert not variants(SOURCE, 'f', HEADER + '\n#define Obj OtherObj', FLAGS)
    assert not variants(SOURCE.replace('s32 arg1,', 'VS arg1,'), 'f', HEADER + '\ntypedef volatile s32 VS;', FLAGS)
    assert not variants(SOURCE.replace('#define OBJ objects', '#define OBJ objects\n#undef OBJ'), 'f', HEADER, FLAGS)
    assert not variants(SOURCE, 'f', HEADER + '\ntypedef volatile u16 V; extern V *strings[];', FLAGS)
    assert not variants(SOURCE, 'f', HEADER.replace('unsigned short u16', 'volatile unsigned short u16'), FLAGS)
    commented = SOURCE.replace('pos(ME.index)->x + x', '/* pos(ME.index)->x */ pos(ME.index)->x + x')
    child = variants(commented, 'f', HEADER, FLAGS)[0][1]
    assert '/* pos(ME.index)->x */ *__repair_coord_x + x' in child
    assert not variants(SOURCE.replace('draw(pos', 'draw(effect(), pos'), 'f', HEADER, FLAGS)


def test_can_rewrite_a_second_draw_with_fresh_names():
    source = SOURCE.replace('    draw(pos(ME.index)->x + x, pos(ME.index)->y + y, strings[0]);',
                            '    draw(pos(ME.index)->x + x, pos(ME.index)->y + y, strings[0]);\n'
                            '    draw(pos(ME.index)->x + x, pos(ME.index)->y + y, strings[0]);')
    first = variants(source, 'f', HEADER, FLAGS)[0][1]
    second = variants(first, 'f', HEADER, FLAGS)
    assert len(second) == 1
    assert '__repair_coord_offset_2' in second[0][1]
    assert 'pos(ME.index)->x + x' not in second[0][1]
