"""Generators for switch_index_wide_copy: the module's own test source (an s16 loop counter with a switch on it), mutated."""
from .common import mutate, test_constants

SAVED = test_constants("switch_index_wide_copy")["SAVED"]

EDITS = [("s16 j;", "s32 j;"), ("s16 j;", "short j;"), ("s16 j;", "unsigned  short j;"), ("s16 j;", "u8 j;"), ("s16 j;", "char x, j;"),
         ("continue;", "j = 2; continue;"), ("switch (j)", "switch (n)"), ("j++", "++j"), ("(j == 1)", "(j == 1 && jj)"),
         ("        do { do {", "        do {"), ("} while (0); } while (0);", "} while (0);"), ("h(e[2]);", "h(e[2]); m(j);"),
         ("break;\n            case 1", "break;\n            case 3"), ("    s32 n;\n", "    s32 n;\n    s32 jj;\n"), ("for (j", "for (  j"),
         ("*(int *)(e + j * 4) = h(e[2]);", "x = j; *(int *)(e + j * 4) = h(e[2]);"), ("j * 4", "e.j"), ("    s16 j;\n", "    s16 j;\n#define Z\n"),
         ("k(j, \"j\")", "k(&j, \"j\")"), ("case 0:", "case 0: do { w(j); } while (0);"), ("j < 3", "j < 3 /* j */"),
         ("        if (g != 0) {", "        f2(1);\n        if (g != 0) {")]


def args(rng):
    src = mutate(rng, SAVED, EDITS, (0, 0, 1, 1, 2, 3))
    if rng.random() < .1:
        src = src.replace("    }\n}\n", "}\n", 1)
    return [src, rng.choice(["f", "f", "f", "g"])]


FUNCTIONS = {"switch_index_wide_copy.variants": args}
