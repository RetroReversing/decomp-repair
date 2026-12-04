"""Generators for goto_arm_label_tail_copy (tests/module_diff.py): the module's test function (a labelled arm falling out of its `if` onto
the `goto join;` after the if/else, with an outside `goto shared;`) mutated so both copy orders and the swapped-arm child fire and each guard declines."""
from . import common

SOURCE = """void pick(s32 n)
{
    s32 w;
    s32 h;
    w = 320;
    h = 240;
    if (n != 2)
    {
        if (n < 5)
        {
            w = 0xA0;
            goto shared;
        }
    }
    else
    {
        if (!(gFlip == 1))
        {
            shared:
            h = 0x78;
        }
        else
        {
            w = 0xA0;
        }
        goto join;
    }
    join:
    use(w, h);
}
"""
EDITS = [
    ("            h = 0x78;", "            h = 0x78;\n            h2 = 1;"), ("            h = 0x78;", "            return;"), ("            h = 0x78;", "            goto join;"),
    ("            h = 0x78;", "            s32 z = 1;"), ("            h = 0x78;", "            while (h) h--;"), ("            h = 0x78;", "            case 3: h = 0;"),
    ("            h = 0x78;", "            other: h = 0x78;"), ("        goto join;", "        goto done;"), ("        goto join;", "        use(1);"),
    ("        goto join;", "        goto shared;"), ("            w = 0xA0;\n            goto shared;", "            goto shared;"),
    ("            w = 0xA0;\n            goto shared;", "            w = f(1);\n            goto shared;"), ("            w = 0xA0;\n            goto shared;", "            use(2);\n            goto shared;"),
    ("            w = 0xA0;\n            goto shared;", "            w = 0xA0; goto shared;"), ("        if (n < 5)\n        {", "        if (n < 5)\n        {\n            goto shared;"),
    ("if (!(gFlip == 1))", "if (gFlip == 1)"), ("if (!(gFlip == 1))", "if (gFlip < 1)"), ("if (!(gFlip == 1))", "if (a && b)"), ("if (!(gFlip == 1))", "if (!(a) && !(b))"),
    ("        else\n        {\n            w = 0xA0;\n        }\n", ""), ("        else\n        {\n            w = 0xA0;\n        }", "        else if (q)\n        {\n            w = 0xA0;\n        }"),
    ("            shared:", "            shared: ;"), ("shared", "sh"), ("    join:\n", "    join: ;\n"), ("    if (n != 2)\n    {", "    if (n != 2)\n    {\n        goto shared;"),
    ("    else\n    {\n        if (!(gFlip", "    else\n    {\n        n = 1;\n        if (!(gFlip"), ("            w = 0xA0;\n        }\n        goto", "            w = 0xA0; /* c */\n        }\n        goto"),
    ("    h = 240;\n", "    h = 240;\n    h = g(h);\n"), ("    h = 240;\n", "    if (n) goto shared;\n    h = 240;\n"), ("pick", "pick2"),
    ("            w = 0xA0;\n            goto shared;", "            w = 0xA0;\n            goto shared;\n        }\n        if (n < 7)\n        {\n            goto shared;"),
]


def args(rng):
    src = common.mutate(rng, SOURCE, EDITS, rounds=(0, 0, 1, 1, 2, 3))
    if rng.random() < .03:
        src = src.replace("}", "", 1)
    return [src, rng.choice(["pick"] * 19 + ["g"])]


FUNCTIONS = {"goto_arm_label_tail_copy.variants": args}
