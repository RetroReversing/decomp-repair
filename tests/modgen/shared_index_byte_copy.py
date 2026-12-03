"""Generators for shared_index_byte_copy: the module test's masked-index if/else function, edited (types, masks, reads, split declaration)."""
from . import common

K = common.test_constants("shared_index_byte_copy")
SOURCE = K["SOURCE"] if "SOURCE" in K else K["SOURCE"]
SPLIT = SOURCE.replace('        s32 idx = a & 0x7F;', '        idx = a & 0x7F;').replace('    if (a & 0x80) {', '    s32 idx;\n    if (a & 0x80) {')
EDITS = [
    ("s32 idx", "u16 idx"), ("s32 idx", "u8 idx"), ("s32 idx", "int idx"), ("s32 idx", "unsigned int idx"), ("s32 idx", "volatile s32 idx"), ("s32 idx", "s16 idx"), ("s32 idx", "unsigned short idx"),
    ("a & 0x7F", "a & 0x7FF"), ("a & 0x7F", "a & 0"), ("a & 0x7F", "a & 0xFF"), ("a & 0x7F", "a & 1"), ("a & 0x7F", "(a >> 1) & 0x7F"), ("a & 0x7F", "a & 0x7FUL"),
    ("p->map2[idx]", "p->map2[0]"), ("p->slot[1] = m;", "p->slot[1] = idx;"), ("} else {", "}\n        if (chan == 9) {"), ("} else {", "} else if (a) {"), ("} else {", "}\n        {"),
    ("p->slot[0] = m;", "idx = 3;"), ("p->slot[0] = m;", "idx++;"), ("u8 m = p->map[idx];", "u8 m;\n            m = p->map[idx];"), ("u8 m = p->map2[idx];", "p->slot[1] = p->map2[idx];"),
    ("u8 m = p->map[idx];", "m = p->map[idx];"), ("u8 m = p->map[idx];", "u8 m = idx;"), ("u8 m = p->map[idx];", "foo(idx); u8 m = 1;"), ("u8 m = p->map2[idx];", "u8 m = p->map2[idx], n;"),
    ("u8 m", "unsigned char m"), ("u8 m", "s32 m"), ("idx_copy", "idx2"), ("void pick", "void pick2"), ("chan != 9", "chan != 9 && goto_x"), ("(chan != 9)", "(chan != 9) /* idx */"),
    ("    if (a & 0x80) {", "    s32 idx_copy;\n    if (a & 0x80) {"), ("    if (a & 0x80) {", "    volatile int z;\n    if (a & 0x80) {"), ("p->map[idx]", "*(p->map + idx)"),
]


def args(rng):
    base = rng.choice([SOURCE, SOURCE, SPLIT])
    src = common.mutate(rng, base, EDITS, rounds=(0, 0, 1, 1, 2))
    name = "pick" if rng.random() > .05 else "missing"
    if "void pick2" in src:
        name = "pick2"
    return [src, name]


FUNCTIONS = {"shared_index_byte_copy.variants": args}
