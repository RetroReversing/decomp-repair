"""Generators for pointer_in_loop_counter (tests/module_diff.py): a byte pointer set once, read a few times, then a loop counter."""
from modgen.common import mutate

SOURCE = '''void load(u8 *header, u32 offset, Obj *obj) {
    u8 *entry;
    s32 m;
    s32 i;

    entry = (u8 *) (offset + (u32) header);
    obj->e = *(u16 *) (entry + 0x12);
    obj->f = *(u16 *) (entry + 0x14);
    for (m = 0; m < 3; m++) {
        obj->v[m] = 0;
    }
    for (i = 0; i < 2; i++) {
        use(i);
    }
}
'''

EDITS = [("    u8 *entry;", "    void *entry;"), ("    u8 *entry;", "    char *entry;"), ("    u8 *entry;", "    unsigned char *entry;"),
         ("    u8 *entry;", "    s8 *entry;"), ("    u8 *entry;", "    u16 *entry;"), ("    u8 *entry;", "    u8* entry;"), ("    u8 *entry;", "    u8 **entry;"),
         ("    s32 m;", "    u32 m;"), ("    s32 m;", "    int m;"), ("    s32 m;", "    unsigned int m;"), ("    s32 m;", "    s16 m;"),
         ("    s32 i;", "    s32 i, j;"), ("    for (m = 0; m < 3; m++) {", "    use(m);\n    for (m = 0; m < 3; m++) {"),
         ("    for (m = 0;", "    for (m == 0;"), ("    for (m = 0;", "    for (i = 0;"), ("    obj->f = ", "    entry = 0;\n    obj->f = "),
         ("    obj->f = ", "    use(&entry);\n    obj->f = "), ("    obj->f = *(u16 *) (entry + 0x14);\n", ""), ("    entry = (u8 *)", "    entry == (u8 *)"),
         ("    for (i = 0; i < 2; i++) {\n        use(i);\n    }\n", "    use(entry);\n"), ("(offset + (u32) header)", "(offset + (u32) header + 1)"),
         ("    obj->f = ", "    entry++;\n    obj->f = "), ("    obj->f = ", "    entry += 2;\n    obj->f = "), ("(entry + 0x14)", "(entry + m)"),
         ("    entry = (u8 *) (offset", "    entry = foo(entry, offset"), ("void load(", "void other(")]
ARCHS = ["", "", "", "mips", "mipsel", "mips3", "x86", "ppc", "arm"]


def args(rng):
    return [mutate(rng, SOURCE, EDITS, (0, 0, 1, 1, 2)), rng.choice(["load"] * 20 + ["other"]), rng.choice(ARCHS)]


FUNCTIONS = {"pointer_in_loop_counter.variants": args}
