"""Generators for case_split_combinations (tests/module_diff.py): a switch whose cases share a temporary that also
loads, updates and stores a byte flag (the pair of rewrites the module combines)."""
from modgen.common import mutate

SOURCE = '''void f(s32 arg0, u8 *m) {
    u32 a;
    u32 b;
    u32 c;
    s32 k;

    k = arg0;
    switch (arg0 & 3) {
    case 0:
        a = *m;
        a |= 1;
        *m = a;
        break;
    case 1:
        a = D_80001000;
        a &= ~2;
        D_80001000 = a;
        c = k + 1;
        break;
    case 2:
        b = k + 3;
        D_80002000 = b;
        break;
    default:
        c = 0;
        D_80003000 = c;
        break;
    }
}
'''

EDITS = [("        a = D_80001000;\n        a &= ~2;\n        D_80001000 = a;\n", "        a = k + 2;\n        c = a * 2;\n"),
         ("        a |= 1;\n", "        a ^= 4;\n"), ("        a |= 1;\n", "        a = (a | 4) & ~1;\n"), ("    u32 a;", "    u32 a = 0;"),
         ("        b = k + 3;", "        a = k + 3;\n        b = a;"), ("        c = 0;", "        a = 0;"), ("    k = arg0;\n", "    k = arg0;\n    a = 0;\n"),
         ("*m = a;", "g(&a);"), ("    case 2:", "    case 0x10:"), ("    u32 b;", "    s32 b;"), ("    u32 c;", "    u32 c;\n    u32 a_0;"),
         ("        a = k + 2;", "        a += k + 2;"), ("void f(", "void g(")]


def args(rng):
    return [mutate(rng, SOURCE, EDITS, (0, 1, 1, 2, 3)), rng.choice(["f"] * 20 + ["g"])]


FUNCTIONS = {"case_split_combinations.variants": args}
