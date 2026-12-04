"""Generators for word_symbol_loop_bases (tests/module_diff.py): m2c loops storing bytes through `idx + &SYM` of word-declared externs."""
from .common import mutate

SOURCE = '''extern M2C_UNK D_A;
extern M2C_UNK D_B;

void f(void) {
    s32 idx;
    s32 i;
    s32 j;
    s32 *tail;

    i = 0;
    do {
        j = 0;
loop_2:
        idx = i + j;
        *(s8 *)(idx + &D_A) = 1;
        tail = (s32 *)(idx + &D_B);
        j += 1;
        *tail = 0;
        if (j <= 0) {
            goto loop_2;
        }
        i += 1;
    } while (i < 4);
}
'''
EDITS = [("do {", "{"), ("} while (i < 4);", "}"), ("extern M2C_UNK D_A;", "extern s8 D_A;"), ("idx = i", "base1 = i"), ("do {", "for (;;) {"), ("do {", "while (i < 4) {"),
         ("(idx + &D_B)", "(&D_B + idx)"), ("(idx + &D_A)", "(&D_A + idx)"), ("*(s8 *)", "*(u8 *)"), ("*(s8 *)", "*(s16 *)"), ("= 1;\n        tail", "= 0x10;\n        tail"),
         ("    s32 *tail;\n", "    s32 *tail;\n    s32 *other;\n"), ("*tail = 0;", "*tail = 0;\n        *tail = 5;"), ("*tail = 0;", "*tail = i;"), ("extern M2C_UNK D_B;", "extern u32 D_B;"),
         ("(idx + &D_B)", "(idx + &D_A)"), ("    s32 idx;\n", "    s32 val;\n    s32 idx;\n"), ("tail = (s32 *)", "tail = (u32 *)"), ("s32 *tail;", "u32 *tail;"),
         ("    i = 0;\n", "    i = 0;\n    x = (idx + &D_A);\n"), ("(idx + &D_A) = 1;", "(idx + &D_A) = 1; (idx + &D_A);"), ("extern M2C_UNK D_B;", "extern M2C_UNK D_B;\nextern M2C_UNK D_C;"),
         ("j = 0;", "j = 0;\n        while (k) { *(s8 *)(idx + &D_B) = 2; }"), ("        *tail = 0;\n", ""), ("    s32 *tail;\n", "    s32 *tail;\n    s32 y;\n    s32 z;\n"),
         ("(s8 *)(idx + &D_A)", "(s8 *)(idx + &D_A + 1)"), ("(idx + &D_A)", "(idx * 2 + &D_A)")]


def args(rng):
    return [mutate(rng, SOURCE, EDITS, rounds=(0, 0, 1, 1, 2, 3)), "f" if rng.random() < .96 else "g"]


FUNCTIONS = {"word_symbol_loop_bases.variants": args}
