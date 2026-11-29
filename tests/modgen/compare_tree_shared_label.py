"""Generators for compare_tree_shared_label (tests/module_diff.py): a void function whose compare tree has a goto into another leaf's label."""
from . import common

SOURCE = '''void f(int op, int value) {
    if (op != 0x20) {
        if (op < 0x21) {
            if (op != 0x10) { return; }
            goto shared;
        } else if (op != 0x30) { return; }
        else { do_three(); }
    } else {
        if (value) { do_two(); }
        else { shared: do_shared(); }
    }
}
'''
EDITS = [("0x10", "0x11"), ("0x20", "0x22"), ("0x30", "0x2f"), ("0x30", "0x40"), ("0x10", "16"), ("0x21", "0x23"), ("op < 0x21", "op <= 0x20"),
         ("int op", "unsigned int op"), ("int op", "volatile int op"), ("int op", "s32 op"), ("int op", "s16 op"), ("int op", "short op"),
         ("shared", "again"), ("goto shared;", "do_x(); goto shared;"), ("goto shared;", "return;"), ("op != 0x10", "op != 0x10U"),
         ("void f", "int f"), ("\n}\n", "\n    finish();\n}\n"), ("if (op != 0x20)", "if (value) goto shared; if (op != 0x20)"),
         ("{ do_three(); }", "{ break; }"), ("do_shared();", "for (;;) { break; }"), ("do_two();", "shared2: do_two();"),
         ("else if (op != 0x30) { return; }", "else if (op != 0x30) { return; } else if (op == 0x31) { return; }"),
         ("if (op < 0x21) {", "if (op < 0x21) { op = 1;"), ("op != 0x30", "op >= 0x31"), ("if (value)", "if (op != 5)"),
         ("else { do_three(); }", "else { goto shared; }"), ("op", "var")]


def args(rng):
    src = common.mutate(rng, SOURCE, EDITS, rounds=(0, 0, 0, 0, 1, 1, 2))
    header = rng.choice([""] * 12 + ["#define do_shared() other()", "#define NULL ((void *)0)", "#undef NULL", "#define op 3", "#define shared2 1", "typedef unsigned s32;"])
    if rng.random() < .05:
        src = src.replace("void f", "typedef int s32;\nvoid f", 1)
    return [src, rng.choice(["f"] * 15 + ["g"]), header]


FUNCTIONS = {"compare_tree_shared_label.variants": args}
