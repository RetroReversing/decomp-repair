"""Generators for packed_layout_repairs: two paired byte decoders (low byte merged with a masked high byte), and a wide object cleared by two words."""
from decomprepair import packed_layout_repairs as _m

HEADER = "typedef unsigned char u8; typedef signed int s32; typedef unsigned int u32; typedef unsigned long long u64;"
DECODE = """void f(u8 *p, u8 *q) {
    s32 a;
    s32 b;
    s32 d1;
    s32 d2;
    s32 h1;
    s32 h2;
    h1 = p[0];
    a = p[1];
    if (h1 & 0x80) { d1 = a | ((h1 & 0x7F) << 8); } else { d1 = a | (h1 << 8); }
    use(d1);
    h2 = p[2];
    b = q[1];
    if (h2 & 128) { d2 = b | ((h2 & 127) << 8); } else { d2 = b | (h2 << 8); }
    use(d2 + 1);
}
"""
DECODE_MUT = [
    ("use(d1);", "use(&a);"), ("use(d1);", "use(a);"), ("use(d1);", ""), ("use(d2 + 1);", ""), ("s32 d2;", "u32 d2;"), ("s32 a;", "u32 a;"), ("s32 a;", "volatile s32 a;"),
    ("a = p[1];", "a = p[1]; a = 1;"), ("a = p[1];", "a = q;"), ("h1 = p[0];\n", ""), ("d1 = a | (h1 << 8);", "d1 = a | (h1 << 8); a = 0;"), ("d2 = b |", "d2 = c |"),
    ("    s32 b;\n", "    s32 b;\n    goto out;\n"), ("(h2 & 128)", "(h2 & 0xFF)"), ("else { d2", "else { d1"), ("use(d2 + 1);", "use(d2 + 1); b = p[1];"),
    ("    s32 d1;", "    s32 d1 = 0;"), ("s32 d1;\n    s32 d2;", "s32 d1, d2;"), ("0x7F) << 8", "0x3F) << 8"), ("h1 = p[0];", "d1 = 2; h1 = p[0];"),
    ("a = p[1];", "if (p) { a = p[1]; }"), ("use(d1);", "use(d1); use(a);"), ("<< 8); }", "<< 8); } a = p[1];"),
]
HEADERS = [HEADER] * 12 + [HEADER + "\n#define a other", HEADER + "\n#include <x.h>", ""]
SYMS = ["gClear", "gOther", "gBig"]
CLEAR = """extern u64 gClear;
volatile u64 gOther;
u64 gBig;
void f(void) {
    s32 x;
    x = 1;
    ((u32 *)&gClear)[0] = 0;
    ((u32 *)&gClear)[1] = 0u;
    ((s32 *)&gBig)[1] = 0;
    ((s32 *)&gBig)[0] = 0;
    ((u32 *)&gOther)[0] = 0; ((u32 *)&gOther)[1] = 0;
}
"""
CLEAR_MUT = [("[0] = 0;\n    ((u32 *)&gClear)[1]", "[1] = 0;\n    ((u32 *)&gClear)[1]"), ("extern u64 gClear;", "extern u32 gClear;"), ("u64 gBig;", "#define gBig other\nu64 gBig;"),
             ("x = 1;", "if (x) {"), ("    ((u32 *)&gClear)[0] = 0;", "    ((u32 *)&gClear)[0] = 1;"), ("extern u64 gClear;", "extern long long gClear;"), ("u64 gBig;", ""),
             ("    x = 1;\n", "    x = 1;\n    use(x);\n"), ("    s32 x;\n", ""), ("((u32 *)&gClear)[1] = 0u;", "((u32 *)&gClear)[0] = 0;")]


def decode_args(rng):
    src = DECODE
    for _ in range(rng.choice([0, 0, 0, 1, 1, 2])):
        old, new = rng.choice(DECODE_MUT)
        src = src.replace(old, new, 1)
    return [src, "f" if rng.random() < .97 else "g", rng.choice(HEADERS)]


def clear_args(rng):
    src = CLEAR
    for _ in range(rng.choice([0, 0, 1, 1, 2])):
        old, new = rng.choice(CLEAR_MUT)
        src = src.replace(old, new, 1)
    objs = rng.sample(SYMS + ["gNone"], rng.randint(0, 4))
    if rng.random() < .5:
        # the declaration may sit in the header instead of the source
        decl = "extern u64 gClear;\n"
        if decl in src:
            src = src.replace(decl, "", 1)
            header = HEADER + "\n" + decl
        else:
            header = HEADER
    else:
        header = rng.choice(HEADERS)
    return [src, "f" if rng.random() < .97 else "g", header, objs]


FUNCTIONS = {"packed_layout_repairs.paired_decoders": decode_args, "packed_layout_repairs.aligned_clear": clear_args}
