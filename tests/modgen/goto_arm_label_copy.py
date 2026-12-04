"""Generators for goto_arm_label_copy (tests/module_diff.py): the module's test source (a label at the head of an `if` arm that a sibling
case jumps into) mutated so the copy fires for one or several gotos and each guard (case labels, loops, declarations, run ends) declines."""
from . import common

SOURCE = '''extern s32 f(void *);
extern void g(s32, s32, s32);
extern s32 gMode, gA, gB;
void h(void *item, s32 draw)
{
    s32 w;
    s32 sel;
    switch (gMode) {
    case 0:
        if (draw & 0xFF) goto draw_box;
        sel = gA;
        goto check;
    case 1:
        if (draw & 0xFF) {
draw_box:
            w = (f(item) * 12) & 0xFC;
            g(1, 2, w);
            gB = 1;
            break;
        }
        sel = gB;
check:
        if (sel == 3)
            gB = 2;
        break;
    }
}
'''
EDITS = [
    ("            break;\n        }", "            continue;\n        }"), ("            break;\n        }", "            return;\n        }"),
    ("            break;\n        }", "            return gB;\n        }"), ("            break;\n        }", "            goto check;\n        }"),
    ("            break;\n        }", "        }"), ("            gB = 1;\n", "            s32 z = 1;\n            gB = z;\n"),
    ("            gB = 1;\n", "            while (gB) gB--;\n"), ("            gB = 1;\n", "            case 7: gB = 1;\n"),
    ("            gB = 1;\n", "            inner: gB = 1;\n"), ("        if (draw & 0xFF) goto draw_box;", "        if (draw & 0xFF) goto draw_box;\n        if (gA) goto draw_box;"),
    ("        if (draw & 0xFF) goto draw_box;", "        if (draw & 0xFF) { goto draw_box; }"), ("        if (draw & 0xFF) goto draw_box;", "        else goto draw_box;"),
    ("        if (draw & 0xFF) goto draw_box;", "        while (gA) { if (gB) goto draw_box; }"), ("        sel = gA;\n        goto check;", "        sel = gA;\n        goto draw_box;"),
    ("draw_box", "box"), ("draw_box:", "draw_box: ;"), ("w = (f(item) * 12) & 0xFC;", "w = (f(item) * 12) & 0xFC; /* c */"),
    ("            g(1, 2, w);", "            g(1, 2, w);\n            g(3, 4, w);"), ("    s32 w;\n", "    s32 w;\n    s32 v;\n"), ("void h", "static void h"),
    ("case 1:", "case 1: case 2:"), ("            w = ", "\t    w = "), ("    switch (gMode) {", "    for (;;) {\n    switch (gMode) {"), ("        break;\n    }\n}", "        break;\n    }\n    }\n}"),
    ("        if (draw & 0xFF) {\ndraw_box:", "        if (draw & 0xFF) { if (gA)\ndraw_box:"), ("            gB = 1;\n", "            if (gB) break;\n            gB = 1;\n"),
    ("        sel = gB;\ncheck:", "        sel = gB;\ncheck: ;"), ("goto check;", "goto check; goto check;"),
]


def args(rng):
    src = common.mutate(rng, SOURCE, EDITS, rounds=(0, 0, 1, 1, 2, 3))
    if rng.random() < .03:
        src = src.replace("}", "", 1)
    return [src, rng.choice(["h"] * 19 + ["g"])]


FUNCTIONS = {"goto_arm_label_copy.variants": args}
