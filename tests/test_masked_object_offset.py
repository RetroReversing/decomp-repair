from decomprepair import registry
from decomprepair.masked_object_offset import variants

FLAGS = '-G0 -mips3 -mgp32 -mfp32 -O1'
SOURCE = '''
void f(int arg1) {
    { u32 __repair_object_offset = (arg1 & 0xFFFF) * sizeof(Obj);
      draw(((Obj *)((u8 *)objects + __repair_object_offset))->index); }
}
'''


def test_stages_the_used_mask_and_scopes_the_real_offset_assignment():
    result = variants(SOURCE, 'f', '', FLAGS)
    assert len(result) == 1
    family, child = result[0]
    assert family == 'masked_object_offset'
    assert '__repair_masked_index = arg1 & 0xFFFF;' in child
    assert 'do { __repair_object_offset = __repair_masked_index * sizeof(Obj); } while (0);' in child
    assert 'objects + __repair_object_offset' in child
    assert any(x.module.endswith('masked_object_offset') for x in registry.declared())


def test_declines_unrelated_or_qualified_expressions():
    assert not variants(SOURCE, 'f', '', '-mgp64')
    assert not variants(SOURCE, 'f', 'typedef volatile unsigned int u32;', FLAGS)
    assert not variants(SOURCE, 'f', '#define arg1 effect()', FLAGS)
    assert not variants(SOURCE.replace('arg1 & 0xFFFF', 'arg1++'), 'f', '', FLAGS)
    assert not variants(SOURCE.replace('u32 __repair_object_offset', 'volatile u32 __repair_object_offset'), 'f', '', FLAGS)
    assert not variants(SOURCE.replace('void f', 'u32 __repair_masked_index; void f'), 'f', '', FLAGS)
