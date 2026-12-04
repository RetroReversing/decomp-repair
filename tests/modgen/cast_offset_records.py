"""Generators for cast_offset_records (tests/module_diff.py): the record builder of tests/test_cast_offset_records.py, mutated."""
from . import common

SOURCE = common.test_constants("cast_offset_records")["SOURCE"]

EDITS = [("i = 0;\n    v0", "i = 0;\n    g(D_80300000);\n    v0"), ("(v0 + i) * 8", "(v0 + i) * 16"), ("i * 2", "i * 4"), ("0x2108", "0x2109"),
         ("extern char D_80200004[];", "extern u8 D_80200004[];"), ("u16 v;", "u16 v;\n    s32 w;"), ("v0 = i * 4;", "v0 = i * 3;"),
         ("(u16 *)(D_80200000 + i * 2)", "(u32 *)(D_80200000 + i * 2)"), ("(u16 *)(D_80300000 + 0x2108 + t)", "(u8 *)(D_80300000 + 0x2108 + t)"),
         ("0x210A", "0x2108"), ("D_80300000", "D_80300004"), ("v0 = 0 * 4;", "v0 = 0 * 04;"), ("i += 1;", "i += 1; t = i << 1;"), ("t = (v0 + i) * 8;", "t = (v0 + i) << 3;"),
         ("extern char D_80300000[];", "extern char D_80300000[];\nextern char D_80300010[];"), ("D_80200000 + i * 2", "&D_80200000 + i * 2"),
         ("*((u16 *) ((D_80300000 + 0x210A) + t))", "*((u16 *) ((D_80300000 + 0x2108) + t))")]


def args(rng):
    src = common.mutate(rng, SOURCE, EDITS, rounds=(0, 0, 0, 1, 1, 2, 3))
    header = rng.choice(["", "", "", "extern char D_80200004[];", "typedef int CastRow_D_80300000;"])
    return [src, rng.choice(["f"] * 15 + ["h"]), header]


FUNCTIONS = {"cast_offset_records.variants": args}
