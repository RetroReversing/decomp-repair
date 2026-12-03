"""Generators for walk_counter_for (tests/module_diff.py): m2c's cursor walks (the module's own SOURCE and MID_STEP sources, and the
`for` form it produces) with edits that break each guard."""
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from common import mutate, test_constants

C = test_constants("walk_counter_for")
SOURCE, MID_STEP = C["SOURCE"], C["MID_STEP"]
PLAIN = '''void f(void *arg0, s32 mode)
{
    s32 i;
    s32 j;
    u32 k;
    void *p;
    char *q;
    s16 tab[8];
    i = 0;
    p = arg0;
    q = tab;
    do {
        put(*((u8 *) (((char *) p) + 4)), *q);
        i += 1;
        p += 8;
        q += 2;
    } while (i < 6);
    j = 0;
    do {
        use(j);
        j++;
    } while (j < 3);
    k = 0;
    do {
        switch (k) { case 0: a(); break; case 8: b(); break; case 5: c(); break; }
        if (k == 4) { d(); }
        k += 4;
    } while (k < 0x10U);
}
'''
S_EDITS = [("n = 0;\n", "n = 1;\n"), ("    k = 0;\n", "    use(p);\n    k = 0;\n"), ("while (n < 4U)", "while (n < 04U)"), ("while (n < 4U)", "while (n < 5U)"), ("p += 4;", "p += 8;"),
           ("p += 4;", "p += 010;"), ("tbl += 1;", "tbl += 2;"), ("(2 * 4)", "(2 * 8)"), ("(2 * 4)", "(3 + 4)"), ("off += 4;", "off += 3;"), ("off += 4;", "off += 0;"), ("case 23:", "case 24:"),
           ("case 8:", "case 9:"), ("off = 0;", "off = 4;"), ("0x10", "0x12"), ("0x10", "0x0"), ("++k;", "k += 1;"), ("++k;", "k++;"), ("k = 0;", "k = 1;"), ("cur2 = arg0;", "cur2 = foo();"),
           ("cur2 = arg0;", "cur2 = arg0 + mode;"), ("tmp = big * 2;", "tmp = big * 2; big = 0;"), ("finish(last);", "finish(last); cur2 = 0;"), ("volatile", ""), ("{\n        tbl = D_Table;\n        p = arg0;\n    }", "tbl = D_Table;\n    p = arg0;"),
           ("u32 off;", "s32 off;"), ("long off;", "int off;"), ("char big;", "char big;\n    u32 off2;"), ("cur += 4;", "cur += 8;"), ("(u32) off", "off"), ("(u32) off", "(u32)off")]
M_EDITS = [("p += 8;", "p += 8;\n            put(92, ch, *((u8 *) (((char *) p) + 0)));"), ("i = 0;", "i = 1;"), ("i += 1;", "i += 2;"), ("i < 16", "i < 17"), ("i < 16", "i < 16U"), ("if (p != NULL)", "if (1)"),
           ("p = rec;", "p = rec + 1;"), ("p = rec;", "p = foo(rec);"), ("ch = i & 0xFF;", "ch = i & 0xFF; i = 0;"), ("s32 ch;", "u32 ch;"), ("s32 i;", "u32 i;"), ("p += 8;", "p += 4;")]
P_EDITS = [("i < 6", "i < 7"), ("q += 2;", "q += 1;"), ("char *q;", "u8 *q;"), ("char *q;", "s32 *q;"), ("s16 tab[8];", "s32 tab[8];"), ("k < 0x10U", "k < 0x11U"), ("case 5:", "case 4:"),
           ("k == 4", "k == 5"), ("k == 4", "4 == k"), ("j++;", "++j;"), ("j++;", "j += 1;"), ("j = 0;", ""), ("i = 0;", "i = 0; i = 0;"), ("use(j);", "use(&j);"), ("p += 8;", "p++;"), ("do {\n        use", "do {\n        continue;\n        use")]
FOR_FORM = None


def source(rng):
    k = rng.random()
    if k < .45:
        return mutate(rng, SOURCE, S_EDITS, rounds=(0, 0, 1, 1, 2))
    if k < .7:
        return mutate(rng, MID_STEP, M_EDITS, rounds=(0, 0, 1, 1, 2))
    return mutate(rng, PLAIN, P_EDITS, rounds=(0, 0, 1, 1, 2))


def args(rng):
    from decomprepair import walk_counter_for
    src = source(rng)
    if rng.random() < .15:
        # the for-form: run the module once and use its child
        name = "walk" if "walk" in src[:40] else ("voices" if "voices" in src[:40] else "f")
        try:
            kids = walk_counter_for.variants(src, name, "")
        except Exception:
            kids = []
        if kids:
            src = rng.choice(kids)[1]
    name = "walk" if "void walk" in src else ("voices" if "void voices" in src else "f")
    return [src, name if rng.random() < .96 else "g", rng.choice(["", "", "", "extern void put();"])]


FUNCTIONS = {"walk_counter_for.variants": args}
