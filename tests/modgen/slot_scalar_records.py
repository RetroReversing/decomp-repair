"""Generators for slot_scalar_records (tests/module_diff.py): m2c's `u8 sp[N]` plus one `s32 spXX` per copied record
(the draft of tests/test_table_search_draft.py with sizes, offsets, declarations and the reads varied)."""
from . import common

DRAFT = """extern s32 gIds;
extern char gCounts[];
extern char gNames[];

void pick(s32 arg0) {
    u8 sp[256];
    s32 sp10;
    s32 sp108;
    s32 *var_a1;
    s32 *var_v1_2;
    char *var_v0;
    char *var_v1;
    s32 var_a2;
    s32 var_v0_2;

    var_v1 = &sp10;
    var_v0 = &gIds;
    do {
        M2C_FIELD(var_v1, s32 *, 0) = M2C_FIELD(var_v0, s32 *, 0);
        M2C_FIELD(var_v1, s32 *, 4) = (s32) M2C_FIELD(var_v0, s32 *, 4);
        M2C_FIELD(var_v1, s32 *, 8) = (s32) M2C_FIELD(var_v0, s32 *, 8);
        M2C_FIELD(var_v1, s32 *, 0xC) = (s32) M2C_FIELD(var_v0, s32 *, 0xC);
        var_v0 += 0x10;
        var_v1 += 0x10;
    } while (var_v0 != (gIds + 0xF0));
    *(s32 *)var_v1 = *(s32 *)var_v0;
    var_v1_2 = gCounts;
    var_a1 = &sp108;
    if ((s32) &gCounts & 3) {
        do {
            M2C_FIELD(var_a1, s32 *, 0) = M2C_UNALIGNED32(M2C_FIELD(var_v1_2, s32 *, 0));
            M2C_FIELD(var_a1, s32 *, 4) = M2C_UNALIGNED32(M2C_FIELD(var_v1_2, s32 *, 4));
            M2C_FIELD(var_a1, s32 *, 8) = M2C_UNALIGNED32(M2C_FIELD(var_v1_2, s32 *, 8));
            M2C_FIELD(var_a1, s32 *, 0xC) = M2C_UNALIGNED32(M2C_FIELD(var_v1_2, s32 *, 0xC));
            var_v1_2 += 0x10;
            var_a1 += 0x10;
        } while (var_v1_2 != (gCounts + 0x30));
    } else {
        do {
            M2C_FIELD(var_a1, s32 *, 0) = (s32) M2C_FIELD(var_v1_2, s32 *, 0);
            M2C_FIELD(var_a1, s32 *, 4) = (s32) M2C_FIELD(var_v1_2, s32 *, 4);
            M2C_FIELD(var_a1, s32 *, 8) = (s32) M2C_FIELD(var_v1_2, s32 *, 8);
            M2C_FIELD(var_a1, s32 *, 0xC) = (s32) M2C_FIELD(var_v1_2, s32 *, 0xC);
            var_v1_2 += 0x10;
            var_a1 += 0x10;
        } while (var_v1_2 != (gCounts + 0x30));
    }
    M2C_FIELD(var_a1, s16 *, 0) = M2C_FIELD(var_v1_2, s16 *, 0);
    M2C_FIELD(var_a1, s8 *, 2) = M2C_FIELD(var_v1_2, s8 *, 2);
    var_a2 = 0;
    if ((&sp10)[var_a2 & 0xFFFF] == arg0) {
        load((&sp10)[var_a2 & 0xFFFF], M2C_FIELD((sp + var_a2), u8 *, 0x108), var_a2, &sp10);
    }
}
"""
EDITS = [("s32 sp10;", "u32 sp10;"), ("s32 sp108;", "M2C_UNK sp108;"), ("s32 sp108;", "u8 sp108;"), ("s32 sp108;", ""), ("s32 sp10;\n", ""), ("s32 sp108;", "s32 sp108;\n    s32 sp108;"),
         ("u8 sp[256];", "u8 sp[0x100];"), ("u8 sp[256];", "char sp[256];"), ("u8 sp[256];", ""), ("&sp108", "&sp10"), ("&sp108", "sp108"), ("(&sp10)[var_a2 & 0xFFFF]", "sp10"),
         ("(&sp10)[var_a2 & 0xFFFF]", "(&sp10)[var_a2]"), ("M2C_FIELD((sp + var_a2), u8 *, 0x108)", "M2C_FIELD((sp + var_a2), s8 *, 0x10A)"),
         ("M2C_FIELD((sp + var_a2), u8 *, 0x108)", "M2C_FIELD((sp + var_a2), u8 *, 0x10)"), ("M2C_FIELD((sp + var_a2), u8 *, 0x108)", "M2C_FIELD((sp + var_a2), u8 *, 0x8)"),
         ("M2C_FIELD((sp + var_a2), u8 *, 0x108)", "sp[var_a2]"), ("&sp10);", "&sp10, sp);"), ("gIds + 0xF0", "gIds + 0x30"), ("gCounts + 0x30", "gCounts + 0x20"),
         ("0x108", "0x00108"), ("0x108", "0o10"), ("&sp10;", "&sp10 + 1;"), ("sp10 = ", "sp10  = "), ("void pick", "void other")]


def args(rng):
    src = common.mutate(rng, DRAFT, EDITS, rounds=(0, 0, 0, 0, 1, 1, 2))
    return [src, rng.choice(["pick"] * 15 + ["nope"])]


FUNCTIONS = {"slot_scalar_records.variants": args}
