"""Generators for byte_cursor_fill_loop (tests/module_diff.py): guarded byte-cursor fill loops, mutated."""
from . import common

NAMES = ["fill", "func_8000C000", "g"]

SOURCE = '''/* é */
extern u16 gCount;
extern void *gFirst;
extern void *gSecond;

void fill(void) {
    s16 *temp_v1;
    u32 var_a1;
    void *var_a0;
    void *var_a2;
    s16 *temp;

    var_a1 = 0;
    if ((*(s32 *)&gCount) != 0) {
        var_a2 = gFirst;
        var_a0 = gSecond;
        do {
            temp_v1 = var_a2 + 0x1000;
            *temp_v1 = 0xFFFF;
            var_a1 += 1;
            var_a2 += 8;
            temp = (s16 *)((s8 *)var_a0 + 0x1000);
            (*temp) = 0xFFFF;
            var_a0 += 8;
        } while (var_a1 < (u32) gCount);
    }
}
'''

FIELD = '''
void fill(s32 count) {
    u32 i;
    void *p;

    i = 0;
    if (count > 0) {
        p = gFirst;
        do {
            i += 1;
            p += 4;
            M2C_FIELD(p, s16 *, 0x10) = 1;
        } while (i < (u32) count);
    }
}
'''

CAST = '''
void fill(u8 *dst, s32 n) {
    s32 i;
    void *a;
    void *b;

    i = 0;
    if (n != 0) {
        a = gA;
        b = gB;
        do {
            *(s32 *)(a + 0x20) = 0x7;
            i += 1;
            *(s32 *)((u8 *)b + 0x20) = 0x7;
            a += 8;
            b += 8;
        } while (i < (u32) n);
    }
}
'''

EDITS = [
    ("0xFFFF", "7"), ("0xFFFF", "0x7FFF"), ("0xFFFF", "-1"), ("0xFFFF", "0xFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF"),
    ("0xFFFF", "val"), ("0xFFFF", "0x1F"), ("0x1000", "010"), ("0x1000", "09"), ("+ 0x1000", "+ 0x1001"), ("+= 8", "+= 3"),
    ("var_a2 += 8;", "var_a2 += 12;"), ("var_a1 += 1;", "var_a1++;"), ("var_a1 += 1;", "++var_a1;"),
    ("var_a1 += 1;", "var_a1 = var_a1 + 1;"), ("var_a1 += 1;", "var_a1 += 1;\n            use();"), ("u32 var_a1;", "s32 var_a1;"),
    ("u32 var_a1;", "u16 var_a1;"), ("(*(s32 *)&gCount) != 0", "gOther != 0"), ("(*(s32 *)&gCount) != 0", "gCount > 0"),
    ("(*(s32 *)&gCount) != 0", "0 < gCount"), ("(*(s32 *)&gCount) != 0", "(u32) gCount != 0"),
    ("(*(s32 *)&gCount) != 0", "gCount != 0"), ("(u32) gCount", "gCount"), ("(u32) gCount", "(u16) gCount"),
    ("var_a1 < (u32) gCount", "var_a1 < gCount"), ("    }\n}", "    } else {\n        use();\n    }\n}"),
    ("    }\n}", "    }\n    use(var_a2);\n}"), ("var_a0 = gSecond;", "var_a0 = gFirst;"),
    ("var_a0 = gSecond;", "var_a1 = gSecond;"), ("s16 *temp_v1;", "s32 *temp_v1;"), ("s16 *temp_v1;", "volatile s16 *temp_v1;"),
    ("void *var_a2;", "u8 *var_a2;"), ("void *var_a2;", "s32 *var_a2;"), ("var_a1 = 0;", "var_a1 = 1;"), ("do {", "do { int q;"),
    ("(s8 *)var_a0", "(u8 *)var_a0"), ("(s8 *)var_a0", "(s32 *)var_a0"), ("(*temp) = ", "*temp = "), ("s16 *temp;", ""),
    ("*temp_v1 = 0xFFFF;", "*temp_v1 = 0xFFFF; *temp_v1 = 1;"), ("while (", "while  ("), ("temp_v1 = var_a2 + 0x1000;", "temp_v1 = (s16 *)var_a2 + 0x1000;"),
    ("i < (u32) count", "i < (u32) other"), ("count > 0", "count != 0"), ("s16 *, 0x10", "s16 *, 0x11"), ("s16 *, 0x10", "s32 *, 0x10"),
    ("p += 4;", "p += 8;"), ("p += 4;", "p += 2;"), ("s16 *, 0x10", "s8 *, 0x10"), ("= 1;", "= 200;"), ("= 1;", "= 0x80;"),
    ("0x7;", "0x80000000;"), ("0x7;", "0xFFFFFFFF;"), ("0x20)", "0x24)"), ("0x7;", "0x8;"), ("(u32) n", "n"), ("n != 0", "n > 0"),
]


def args(rng):
    name = rng.choice(NAMES)
    r = rng.random()
    if r < 0.03:
        return [common.c_text(rng, 20), name]
    base = rng.choice([SOURCE] * 5 + [FIELD, CAST, CAST + FIELD.replace("fill", "other")])
    src = common.mutate(rng, base, EDITS, rounds=(0, 0, 0, 1, 1, 2))
    fn = name if rng.random() < 0.94 else "other"
    return [src.replace("fill", fn), name]


FUNCTIONS = {"byte_cursor_fill_loop.variants": args}
