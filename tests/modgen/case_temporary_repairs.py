"""Generators for case_temporary_repairs (tests/module_diff.py): a switch whose cases share temporaries."""
from modgen.common import mutate

SOURCE = '''void f(s32 arg0, s32 *out) {
    u32 a;
    u32 b;
    u32 c;
    s32 k;

    k = arg0;
    switch (arg0 & 3) {
    case 0:
        a = k + 1;
        out[0] = a;
        break;
    case 1:
        a = k + 2;
        c = a * 2;
        out[1] = c;
        break;
    case 2:
        b = k + 3;
        out[2] = b;
        break;
    default:
        c = 0;
        out[3] = c;
        break;
    }
}
'''

EDITS = [("    k = arg0;\n", "    k = arg0;\n    a = 0;\n"), ("        a = k + 2;\n", "        c = a + 2;\n        a = k + 2;\n"),
         ("        a = k + 2;\n", "        a += k + 2;\n"), ("        a = k + 2;\n", "        a = a + 2;\n"),
         ("        a = k + 2;\n", "        if (k) {\n            a = k + 2;\n        }\n        c = a;\n"), ("out[0] = a;", "g(&a);"),
         ("        out[2] = b;", "again:\n        out[2] = b;"), ("        out[2] = b;\n", "        if (k) {\n    case 7:\n            out[2] = b;\n        }\n"),
         ("    u32 a;", "    u32 a = 0;"), ("    u32 c;", "    u32 c;\n    u32 a_0;"), ("    u32 b;", "    s32 b;"),
         ("    case 0:", "    case 0x10:"), ("    default:", "    case 3:"), ("    case 2:\n        b = k + 3;", "    case 2:\n        a = k + 3;"),
         ("        c = 0;", "        a = 0;"), ("    u32 a;", "    u32 a, z;"), ("    u32 b;", "    u32 b[2];"), ("u32 c;", "u32 *c;"),
         ("    switch (arg0 & 3) {", "    switch (arg0 & 3) {\n    switch (k) {\n    case 5:\n        b = 1;\n        break;\n    }"),
         ("f(s32", "g(s32"), ("        break;\n    default", "    default"), ("    u32 b;", "    u32  b;"), ("    case 1:", "    case 1: case 4:"),
         ("        out[1] = c;", "        out[1] = c + b;"), ("out[3] = c;", "out[3] = a;"), ("    s32 k;", "    s32 k;\n    u32 d;"),
         ("        c = 0;\n", "        d = 0;\n        c = d;\n"), ("    u32 c;", "    u32 a_1;\n    u32 c;")]


def args(rng):
    return [mutate(rng, SOURCE, EDITS, (0, 0, 1, 1, 2)), rng.choice(["f"] * 15 + ["g"])]


FUNCTIONS = {"case_temporary_repairs.variants": args}
