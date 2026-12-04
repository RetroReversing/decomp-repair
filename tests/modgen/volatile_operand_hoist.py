"""Generators for volatile_operand_hoist (tests/module_diff.py): `off = base - 0x109; format(dst, src, scaled(base) + off);` with an inline reading a volatile byte."""
from modgen.common import mutate

SOURCE = '''static inline s32 scaled(u8 *p) {
    return *p;
}

void f(u8 *dst) {
    volatile u8 base;
    s32 off;
    off = base - 0x109;
    format(dst, src, scaled(base) + off);
}
'''
EDITS = [("static inline s32", "inline s32"), ("static inline s32", "inline static u32"), ("static inline s32", "static inline float"), ("static inline s32", "static inline char *"),
         ("static inline s32", "static inline unsigned int"), ("static inline s32", "static inline long"), ("    volatile u8 base;\n", "    u8 base;\n"),
         ("    volatile u8 base;\n", "    volatile u8 base, other;\n"), ("off = base - 0x109;", "off = helper(base);"), ("off = base - 0x109;", "off = *base;"),
         ("off = base - 0x109;", "off = base->x + 1;"), ("off = base - 0x109;", "off = 1;"), ("off = base - 0x109;", "off = volatile_thing;"),
         ("scaled(base) + off", "off + scaled(base)"), ("scaled(base) + off", "scaled(base) - off"), ("scaled(base) + off", "scaled(other) + off"), ("scaled(base) + off", "scaled(3) + off"),
         ("scaled(base) + off", "scaled(base) * off"), ("scaled(base) + off", "scaled(base) + off + scaled(base) + off"), ("format(", "if ("), ("format(", "return("),
         ("dst, src, ", ""), ("    format(", "    other = 3;\n    format("), ("\n    format(", "\n\n    format("), ("void f", "void g"), ("    s32 off;\n", "    s32 off;\n    s32 __repair_volatile_read;\n"),
         ("    s32 off;\n", "    s32 off, extra;\n"), ("off = base - 0x109;", "off = base - 0x109; extra = 1;"), (");\n}", ");\n    format(dst, src, scaled(base) + off);\n}")]
HEADERS = ["", "", "", "static inline u16 other(u8 *p);", "inline int scaled(u8 *p);", "static inline float scaled(u8 *p);"]


def args(rng):
    return [mutate(rng, SOURCE, EDITS, (0, 0, 1, 1, 2)), rng.choice(["f"] * 20 + ["g"]), rng.choice(HEADERS)]


FUNCTIONS = {"volatile_operand_hoist.variants": args}
