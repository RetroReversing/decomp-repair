"""Generators for masked_local_narrow (tests/module_diff.py): word locals set only from `expr & MASK`."""
from modgen.common import mutate

SOURCE = '''void f(s32 flags) {
    s32 index;
    u32 wide;
    s32 plain;
    index = flags & 0xF;
    wide = 0x1FF & flags;
    plain = flags;
    use(index, wide, plain);
}
'''
EDITS = [("    s32 index;\n", "    register s32 index;\n"), ("    s32 index;\n", "    s32 index = 0;\n"), ("    s32 index;\n", "    s32 *index;\n"), ("    s32 index;\n", "    s32 index[4];\n"),
         ("    s32 index;\n", "    volatile s32 index;\n"), ("    s32 index;\n", "    signed int index;\n"), ("    s32 index;\n", "    unsigned index;\n"), ("    s32 index;\n", "    float index;\n"),
         ("    s32 index;\n", "    s32 index;\n    s32 index;\n"), ("    s32 index;\n", "    long index;\n"), ("flags & 0xF;", "flags & 0xFF;"), ("flags & 0xF;", "flags & 0x1FFFF;"),
         ("flags & 0xF;", "flags & 15u;"), ("flags & 0xF;", "flags & 0;"), ("flags & 0xF;", "flags & 010;"), ("flags & 0xF;", "(flags >> 2) & 0xF;"), ("flags & 0xF;", "flags & 0xF | 1;"),
         ("flags & 0xF;", "flags & mask;"), ("    index = flags & 0xF;\n", "    index = flags & 0xF;\n    index = flags & 0x3;\n"), ("    index = flags & 0xF;\n", "    index = flags & 0xF;\n    index = flags;\n"),
         ("    index = flags & 0xF;\n", "    index = flags & 0xF;\n    index++;\n"), ("    index = flags & 0xF;\n", "    index = flags & 0xF;\n    index |= 1;\n"),
         ("    index = flags & 0xF;\n", "    index = flags & 0xF;\n    use(&index);\n"), ("    index = flags & 0xF;\n", "    index = flags & 0xF;\n    x = a && index;\n"),
         ("    index = flags & 0xF;\n", "    if (flags) index = flags & 0xF;\n"), ("    index = flags & 0xF;\n", "    index = flags & 0xF;\n    if (index == 3) {}\n"),
         ("    index = flags & 0xF;\n", "    index = flags & 0xF;\n    index <<= 1;\n"), ("    index = flags & 0xF;\n", ""), ("void f(s32 flags)", "void f(s32 flags, s32 index)"),
         ("    plain = flags;\n", "    plain = flags & 0x7;\n"), ("    wide = 0x1FF & flags;\n", "    wide = 0xF & flags;\n"), ("    wide = 0x1FF & flags;\n", "    wide = 0x1FF & flags;\n    wide = flags & 0xFF;\n"),
         ("void f", "void g"), ("    s32 plain;\n", "    s32 plain, again;\n"), ("    s32 index;\n", "    u32 index;\n"), ("    use(", "    index = flags & 1;\n    use(")]


def args(rng):
    return [mutate(rng, SOURCE, EDITS, (0, 1, 1, 2, 3)), rng.choice(["f"] * 20 + ["g"])]


FUNCTIONS = {"masked_local_narrow.variants": args}
