"""Generators for byte_table_record_locals (tests/module_diff.py): the record source of tests/test_byte_table_record_locals.py, mutated."""
from . import common

SOURCE = common.test_constants("byte_table_record_locals")["SOURCE"]

EDITS = [("extern char D_80100000[];", "extern u8 D_80100000[];"), ("extern char D_80100000[];", "extern unsigned char D_80100000[];"),
         ("extern char D_80100000[];", "extern char D_80100000[4];"), ("extern char D_80100000[];", "extern char D_80100000[];\nextern s8 D_80100010[];"),
         ("(*temp) = (u16)", "g(temp);\n        (*temp) = (u16)"), ("(*temp) = (u16)", "*temp = (u16)"), ("D_80100000", "D_80100004"),
         ("base = 0;", "base = 0;\n    base = D_80100000;"), ("base = D_80100000;", "base = D_80100000 + 4;"), ("index = (*(u8 *)((s8 *)arg0 + 0x20)) * 6;", "index = 3;"),
         ("(*(u16 *)((s8 *)(base + index) + 4))", "*(u16 *)((s8 *)(base + index) + 4)"), ("(u16 *)((s8 *)(((*", "(u32 *)((s8 *)(((*"),
         ("(*(u16 *)((s8 *)arg0 + 0));", "(*(s32 *)((s8 *)arg0 + 0));"), ("(*(u16 *)((s8 *)arg0 + 0));", "(*(u32 *)((s8 *)arg0 + 0));"),
         ("*(((*(u8 *)", "*(((*(u8 *)"), ("void f(void *arg0) {", "void f(void *arg0) {\n    s32 __load0;"), ("* 6)", "* 8)"), ("0x20", "0x21"),
         ("    {\n        u16 *temp;", "    {\n        u16 *temp;\n        u16 *tmp2;"), ("u8 *base;", "u8 *base;\n    u8 *other;"), ("(*temp)", "(*temp) + 1"),
         ("} while (0);", "} while (0);\n    return;"), ("index = (*(u8", "index = 1 + (*(u8"), ("<<", "<<"), (" * 6", " << 1")]


def args(rng):
    src = common.mutate(rng, SOURCE, EDITS, rounds=(0, 0, 1, 1, 2, 3))
    header = rng.choice([""] * 6 + ["extern char D_80100000[];", "extern u8 other;"])
    return [src, rng.choice(["f"] * 15 + ["g"]), header]


FUNCTIONS = {"byte_table_record_locals.variants": args}
