"""Generators for embedded_if_tree_switch: the module test's screen-layout tree, m2c's early-return compare trees in a void function, edited."""
from . import common

SOURCE = common.test_constants("embedded_if_tree_switch")["SOURCE"]
GUARDED = '''void f(void)
{
    s32 v;
    u16 w;
    s32 a;
    s32 b;

    v = gState;
    w = gWord;
    a = 0;
    if (v != 1)
    {
        a = 5;
        if (v != 2)
        {
            return;
        }
        b = 3;
        a = 7;
    }
    else
    {
        a = 1;
        b = 2;
    }
}
'''
GUARDED2 = '''void tri(void)
{
    u16 mode;
    s32 x;
    s32 y;

    mode = gMode;
    x = 0;
    if ((s32) mode >= 3)
    {
        x = 1;
        if (mode != 4)
        {
            return;
        }
        y = 4;
    }
    else
    {
        if (mode != 0) { x = 2; } else { y = 9; }
    }
}
'''
EDITS = [
    ("width = 80.0f;\n                    height", "return;\n                    height"), ("gCount < 5", "gCount < 6"), ("gCount < 5", "gCount <= 4"), ("gCount >= 3", "gCount > 2"),
    ("gCount != 2", "gCount == 2"), ("gCount != 2", "gCount != 0x2"), ("gCount != 2", "gCount != 02"), ("gCount != 2", "gCount != - 2"), ("gCount != 2", "gCount != -2"),
    ("gCount >= 3", "gCount >= 30"), ("gCount < 5", "gCount < 50"), ("gFlip == 1", "gCount == 1"), ("gFlip == 1", "gCount > 7"), ("height = 60.0f;\n        }\n    }", "height = 60.0f;\n            gCount = 1;\n        }\n    }"),
    ("        else\n            if (gFlip == 1)\n        {", "        else if (gFlip == 1)\n        {"), ("draw(width, height);", "gCount++;\n    draw(width, height);"), ("    if (gMode != 0)", "    s32 gCount;\n    if (gMode != 0)"),
    ("width = 80.0f;", "width = 80.0f; goto done;"), ("f32 width;", "u8 gCount;\n    f32 width;"), ("f32 width;", "s32 gCount;\n    f32 width;"), ("    if (gMode != 0)", "    gCount = 5;\n    if (gMode != 0)"),
    ("gMode != 0", "(s32) gCount != 3"), ("            if (gCount >= 3)", "            while (gCount) { x(); }\n            if (gCount >= 3)"), ("        }\n        else\n            if", "        }\n        else {\n            if"),
    ("height = 60.0f;\n        }\n    }", "height = 60.0f;\n        } }\n    }"), ("void f(void)", "int f(void)"), ("void f(void)", "void g(void)"),
]
G_EDITS = [
    ("v != 2", "v != 3"), ("return;", "a = 9;\n            return;"), ("v != 1", "v == 1"), ("a = 5;\n", "a = f();\n"), ("a = 5;\n", "a = 5; b = (a + 1);\n"), ("(s32) mode >= 3", "(s32) mode >= 0x3"),
    ("mode != 4", "mode != 04"), ("mode != 4", "mode != 0x4U"), ("void f", "int f"), ("void tri", "int tri"), ("b = 3;", "b = 3; return;"), ("    v = gState;", "    v = gState;\n    v++;"),
    ("a = 7;\n    }", "a = 7;\n    }\n    done();"), ("        a = 1;\n        b = 2;", "        a = 1;\n        if (w) { b = 2; }"), ("x = 1;", "x = g(1);"), ("mode != 0", "mode != 1"),
    ("    if (v != 1)", "    if ((s32) v != 1)"), ("u16 w;", "u8 w;"), ("v != 2)", "v != 2 && w)"), ("        if (v != 2)\n        {\n            return;\n        }\n", "        if (v != 2) { return; }\n"),
]


def args(rng):
    r = rng.random()
    if r < .4:
        src, edits, name = SOURCE, EDITS, "f"
    elif r < .7:
        src, edits, name = GUARDED, G_EDITS + EDITS[:0], "f"
    elif r < .9:
        src, edits, name = GUARDED2, G_EDITS, "tri"
    else:
        src, edits, name = SOURCE + GUARDED2.replace("tri", "tri2") + GUARDED.replace("void f", "void f2"), EDITS + G_EDITS, rng.choice(["f", "tri2", "f2"])
    src = common.mutate(rng, src, edits, rounds=(0, 0, 1, 1, 2, 3))
    if rng.random() < .05:
        name = "missing"
    return [src, name]


FUNCTIONS = {"embedded_if_tree_switch.variants": args}
