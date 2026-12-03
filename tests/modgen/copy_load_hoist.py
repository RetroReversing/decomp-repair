"""Generators for copy_load_hoist: the module test's object initialiser and cell updates, edited."""
from . import common

K = common.test_constants("copy_load_hoist")
COPY, UPDATE = K["COPY"], K["UPDATE"]
EDITS = [
    ("M2C_FIELD(a, f32 *, 0xC)", "*(f32 *)((s8 *)a + 0xC)"), ("M2C_FIELD(b, f32 *, 0xC)", "*(f32 *)((s8 *)b + 0xC)"), ("M2C_FIELD(a, s32 *, 0x80) = 0x14;", "M2C_FIELD(b, s32 *, 0xC) = 0x14;"),
    ("M2C_FIELD(a, s32 *, 0x80) = 0x14;", "poke(a);"), ("M2C_FIELD(a, s32 *, 0x80) = 0x14;", "b = a;"), ("s16 *p;", "volatile s16 *p;"), ("f32 *, 0xC) = (f32)", "M2C_UNK *, 0xC) = (f32)"),
    ("s16 *p;", "s16 *p;\n    s32 temp_copy;"), ("(f32) M2C_FIELD(b, f32 *, 0xC)", "M2C_FIELD(b, f32 *, 0xC)"), ("(f32) M2C_FIELD(b, f32 *, 0xC)", "(s32) M2C_FIELD(b, f32 *, 0xC)"),
    ("0xC)", "012)"), ("0xC)", "0xCU)"), ("0xC)", "0xC)"), ("do { M2C_FIELD(a, f32 *, 8)", "do { poke(a); M2C_FIELD(a, f32 *, 8)"), ("0x19;", "0x19; p = 0;"),
    ("    M2C_FIELD(a, s32 *, 0x64) = 0x19;\n", "    M2C_FIELD(a, s32 *, 0x64) = 0x19;\n    if (p) { M2C_FIELD(a, s32 *, 0x70) = 1; }\n"), ("    p = look(b);\n", "    p = look(b);\n    while (p) { M2C_FIELD(a, s32 *, 0x70) = 1; M2C_FIELD(a, f32 *, 0xC) = (f32) M2C_FIELD(b, f32 *, 0xC); }\n"),
    ("M2C_FIELD(a, s32 *, 0x18) = (s32) (M2C_FIELD(a, s32 *, 0x18) + 0x4B4);", "M2C_FIELD(a, s32 *, 0x18) += 0x4B4;"), ("reset(a);", "reset(a);\n    M2C_FIELD(b, s32 *, 0x20) = 1;"),
    ("(s32) (M2C_FIELD(a, s32 *, 0x10) + 0x1000)", "(M2C_FIELD(a, s32 *, 0x10) + 0x1000)"), ("(s32) (M2C_FIELD(a, s32 *, 0x10) + 0x1000)", "(s32) (0x1000 + M2C_FIELD(a, s32 *, 0x10))"),
    ("0xA)", "0xA << 1)"), ("do { ", "do { t = 1; "), (" while (0);", " while (1);"), ("0x10)", "0x14)"), ("a, s32 *, 0x80", "a, s32 *, 0x10"), ("t;", "t, u;"),
    ("M2C_FIELD(a, s32 *, 0x80) = (s32) (M2C_FIELD(a, s32 *, 0x80) + 0xA);", "M2C_FIELD(a, s32 *, 0x80) *= 3;"), ("(s32) (M2C_FIELD", "(s32) (M2C_FIELD"), ("void tick", "void tick2"),
    ("reset(a);", "t = 0;"), ("reset(a);", "t++;"), ("a, s32 *, 0x18", "a, s64 *, 0x18"), ("s32 *", "s16 *"), ("0x4B4", "0x4B4 + t"),
]


def args(rng):
    base = rng.choice([COPY, COPY, UPDATE, UPDATE, COPY + UPDATE])
    src = common.mutate(rng, base, EDITS, rounds=(0, 0, 1, 1, 2, 3))
    name = {"init": "init", "tick": "tick"}.get(rng.choice(["init", "tick"]))
    if base == COPY:
        name = "init"
    elif base == UPDATE:
        name = "tick"
    if rng.random() < .05:
        name = "missing"
    return [src, name]


FUNCTIONS = {"copy_load_hoist.variants": args}
