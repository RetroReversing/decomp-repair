"""Generators for o1_register_forms (tests/module_diff.py): -O1 spellings (cse fences, borrowed locals, address fences, float steps), mutated."""
from .common import mutate

SOURCE = '''void f(s32 i, s32 y) {
    s32 n;
    f32 *p;
    f32 x;

    if (i == 2) {
        n = i + 1;
        draw(n);
    } else {
        if (table[i] != 0) {
            frame(1, 2);
            picture(table[i]);
        }
        row(i * 14 + 0x3A + y);
    }
    p = &base;
    p->a = 1;
    p = BASE;
    x += 1.0f;
    x -= 1.0F;
    x += 1.5f;
}
'''
EDITS = [
    ("        draw(n);\n", "        row(i * 14 + y);\n        draw(n);\n"), ("    s32 n;\n", "    s32 n;\n    s32 m;\n"), ("    s32 n;\n", "    s32 n, m;\n"), ("    s32 n;\n", "    int n;\n"),
    ("    s32 n;\n", "    u32 n;\n    long k;\n"), ("row(i * 14 + 0x3A + y)", "row(i * 14 + 0x3A + y, i * 0x10 + 1)"), ("row(i * 14 + 0x3A + y)", "row(y, 3 * 7 + 1)"),
    ("row(i * 14 + 0x3A + y)", "row(n * 14 + 0x3A + y)"), ("        n = i + 1;\n", ""), ("        n = i + 1;\n", "        n++;\n"), ("        n = i + 1;\n", "        n += 2;\n"),
    ("        n = i + 1;\n", "        &n;\n"), ("        n = i + 1;\n", "        n = i + 1;\n        q = &n;\n"), ("    if (i == 2) {", "    n = y;\n    if (i == 2) {"),
    ("        row(i", "        {\n        n = 4;\n        row(i"), ("    p = &base;\n", "    p = &base;\n    do { } while (0);\n"), ("    p = &base;\n", "    p = base_call();\n"),
    ("    p = &base;\n", "    p = (f32 *) 4;\n"), ("    p = BASE;", "    p = base_table[3];"), ("    p = BASE;", "    p = Table;"), ("    f32 *p;\n", "    f32 p;\n"), ("    x += 1.0f;", "    x += 1.0;"),
    ("    x += 1.0f;", "    x += 1.f;"), ("    x -= 1.0F;", "    x -= 1F;"), ("    x -= 1.0F;", "    x +=1.00f ;"), ("table[i]", "table[i][j]"), ("table[i] != 0", "table[i] != 0 && other[i]"),
    ("table[i] != 0", "x"), ("            frame(1, 2);\n", "            frame(1, 2);\n            frame(3, 4);\n            tail(table[i]);\n"), ("            frame(1, 2);\n", "            frame(1, other[i]);\n"),
    ("            picture(table[i]);\n", "            do { } while (0); picture(table[i]);\n"), ("            picture(table[i]);\n", "            if (x) picture(1);\n"),
    ("void f", "void f /* __LINE__ */"), ("    if (i == 2) {", "    switch (y) { case 1: n = 2; row(n * 3 + 1); break; }\n    if (i == 2) {"),
    ("        row(i", "        wait(n++); row(i"), ("        row(i * 14", "        row(f(i) * 14"), ("        row(i * 14", "        row((i) * 14"), ("        row(i * 14", "        row(i * 0x1F"),
]
HEADERS = ["", "", "extern s32 table[];\n"]


def args(rng):
    src = mutate(rng, SOURCE, EDITS, rounds=(0, 0, 1, 1, 2, 3))
    return [src, rng.choice(["f"] * 15 + ["g"]), rng.choice(HEADERS)]


FUNCTIONS = {"o1_register_forms.variants": args}
