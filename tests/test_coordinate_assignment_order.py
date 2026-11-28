from decomprepair import registry
from decomprepair.coordinate_assignment_order import variants

FLAGS = '-G0 -mips3 -mgp32 -mfp32 -O1'
SOURCE = '''
void f(void) {
    { u32 __repair_coord_offset, __repair_coord_base; u16 *__repair_coord_x, *__repair_coord_y;
      __repair_coord_offset = (u32)index * 4; __repair_coord_base = (u32)coords;
      do { __repair_coord_x = (u16 *)(__repair_coord_offset + __repair_coord_base); } while (0);
      __repair_coord_y = (u16 *)(__repair_coord_base + __repair_coord_offset);
      draw(*__repair_coord_x, __repair_coord_y[1]); }
}
'''


def test_reorders_only_the_two_real_assignments():
    result = variants(SOURCE, 'f', '', FLAGS)
    assert len(result) == 1
    family, child = result[0]
    assert family == 'coordinate_assignment_order'
    assert 'do { __repair_coord_y = (u16 *)(__repair_coord_base + __repair_coord_offset); } while (0);' in child
    assert '__repair_coord_x = (u16 *)(__repair_coord_offset + __repair_coord_base);' in child
    assert 'draw(*__repair_coord_x, __repair_coord_y[1]);' in child
    assert any(x.module.endswith('coordinate_assignment_order') for x in registry.declared())


def test_rejects_changed_or_volatile_shape():
    assert not variants(SOURCE, 'f', '', '-mgp64')
    assert not variants(SOURCE.replace('u32 __repair', 'volatile u32 __repair'), 'f', '', FLAGS)
    assert not variants(SOURCE, 'f', 'typedef volatile unsigned int u32;', FLAGS)
    assert not variants(SOURCE.replace('__repair_coord_base + __repair_coord_offset', '__repair_coord_base + effect()'), 'f', '', FLAGS)
    assert not variants(SOURCE, 'f', '#define __repair_coord_x other', FLAGS)
