"""Generators for nested_record_view (tests/module_diff.py): the saved N64 draft and the one-statement draft of
tests/test_nested_record_view.py with strides, offsets, casts, locals and the slot read varied."""
import random

PRELUDE = '''#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))
extern s32 D_80096A0C;
extern s16 D_80096B10;
'''

SAVED = PRELUDE + '''void f(s32 arg0) {
    void *temp_s4;

    {
        s32 base = D_80096A0C;
        s32 rec = M2C_FIELD((base + (D_80096B10 * 0x10)), u8 *, 0x298A) * 0x510 + 0xA8 + base;
        s32 span = (arg0 * 0xC) + 0x39A;
        temp_s4 = (void *)(rec + span);
    }
    g(temp_s4);
}
'''

ONE = PRELUDE + '''void f(s32 arg0) {
    s32 temp_s4;
    temp_s4 = (M2C_FIELD(D_80096A0C + (D_80096B10 * 0x10), u8 *, 0x298A) * 0x510) + 0xA8 + D_80096A0C + ((arg0 * 0xC) + 0x39A);
    g(temp_s4);
}
'''

EDITS = [
    ("0x510", "0x400"), ("0x510", "0x20"), ("0xC", "0x10"), ("0xC", "12"), ("0xC", "0"), ("0xC", "010"), ("0x10)", "0x10UL)"), ("0x10)", "0x0)"),
    ("0xA8", "0xA8UL"), ("0x39A", "0x2"), ("0x39A", "0x6000"), ("u8 *", "u16 *"), ("u8 *", "s8 *"), ("u8 *", "s32 *"), ("0x298A", "0x298B"),
    ("0x298A", "0x2989"), ("D_80096A0C + (D_80096B10", "D_80096A0D + (D_80096B10"), ("(arg0 * 0xC)", "(0xC * arg0)"), ("arg0 * 0xC", "arg0 * 0x510"),
    ("(void *)(rec + span)", "(void *)(rec - span)"), ("(void *)(rec + span)", "(rec + span)"), ("(void *)(rec + span)", "(s32)(rec + span)"),
    ("s32 span = (arg0 * 0xC) + 0x39A;", "s32 span = (arg0 * 0xC) + 0x39A;\n        s32 extra = 3;"), ("+ 0xA8 + base", "+ base + 0xA8"),
    ("temp_s4 = ", "temp_s4 = (void *) "), ("void *temp_s4;", "s32 temp_s4;"), ("g(temp_s4);", "g(temp_s4, rec);"), ("g(temp_s4);", "asm(\"x\");"),
    ("+ 0x39A", ""), ("+ 0xA8", ""), ("0x298A", "0x298A + 4"), ("D_80096B10 * 0x10", "D_80096B10 * 0x10 * 2"), ("D_80096B10 * 0x10", "k << 4"),
    ("arg0 * 0xC", "arg0 * 0xC * 3"), ("s32 base = D_80096A0C;", "s32 base = D_80096A0C + 1;"), ("u8 *, 0x298A", "unsigned char *, 0x298A"),
    ("u8 *, 0x298A", "signed  short *, 0x298A"),
]


def args(rng):
    src = rng.choice([SAVED, SAVED, ONE])
    for _ in range(rng.choice([0, 0, 1, 1, 2, 3])):
        old, new = rng.choice(EDITS)
        src = src.replace(old, new, 1)
    return [src, rng.choice(["f"] * 25 + ["g"])]


FUNCTIONS = {"nested_record_view.variants": args}
