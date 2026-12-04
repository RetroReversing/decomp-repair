"""Generators for scale_scratch_reuse (tests/module_diff.py): a byte test of a memory read, and a count scaled to a byte offset."""
from modgen.common import mutate

SOURCE = '''void load(u8 *data, Obj *obj) {
    s32 offset;
    s32 temp;
    u8 b;

    if (data[0] == 'M') {
        use(1);
    }
    offset = obj->count * 0x10;
    use(offset);
    temp = 0;
}
'''

EDITS = [("obj->count * 0x10", "obj->count << 4"), ("obj->count * 0x10", "obj->count * 8"), ("obj->count * 0x10", "obj->count * 12"),
         ("obj->count * 0x10", "obj->count * 1"), ("obj->count * 0x10", "obj->count * 016"), ("obj->count * 0x10", "obj->count << 0x3"),
         ("obj->count * 0x10", "obj->count * 99999999999999999999999999999999999999999"), ("obj->count * 0x10", "obj->arr[2] * 32"),
         ("obj->count * 0x10", "*(u16 *) (p) * 2"), ("obj->count * 0x10", "count * 4"), ("s32 offset;", "u32 offset;"), ("s32 offset;", "int offset;"),
         ("s32 offset;", "u8 offset;"), ("s32 offset;", "unsigned int offset;"), ("s32 offset;", "long offset;"), ("    use(offset);", "    use(&offset);"),
         ("data[0] == 'M'", "data[0] != 'M'"), ("data[0] == 'M'", "data[1] == 0x4d"), ("data[0] == 'M'", "obj->tag == -1"), ("data[0] == 'M'", "b == 3"),
         ("data[0] == 'M'", "temp == 3"), ("data[0] == 'M'", "offset == 3"), ("data[0] == 'M'", "*p == '\\n'"), ("data[0] == 'M'", "data[0] == 'MM'"),
         ("    use(offset);\n", "    use(offset);\n    if (obj->flag == 1) {\n        use(2);\n    }\n"), ("    temp = 0;\n", ""),
         ("    if (data[0]", "    use(offset);\n    if (data[0]"), ("    temp = 0;", "    offset = 1;"), ("    u8 b;\n", "    u8 b;\n    u32 offset;\n"),
         ("void load(", "void other(")]


def args(rng):
    return [mutate(rng, SOURCE, EDITS, (0, 0, 1, 1, 2, 3)), rng.choice(["load"] * 20 + ["other"])]


FUNCTIONS = {"scale_scratch_reuse.variants": args}
