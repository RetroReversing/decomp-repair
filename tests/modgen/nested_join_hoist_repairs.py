"""Generators for nested_join_hoist_repairs (tests/module_diff.py): the nested-label switch of
tests/test_nested_join_hoist_repairs.py with arms, labels, jumps and the arm's trailing code varied."""
import random

from modgen.common import mutate

SOURCE = '''void f(s32 k, s32 a, s32 b)
{
    s32 v;
    s32 r;
    switch (k)
    {
        case 1:
            if (a == 0) {
                if (b != 0) {
                    v = first();
block_1:
                    if (v == 0) {
                        goto block_2;
                    }
                } else {
                    r = second();
block_2:
                    third(r);
                }
            }
            break;
        case 2:
            if (a != 0) {
                if (b == 0) {
                    goto block_2;
                }
                v = other();
                goto block_1;
            }
            break;
        case 3:
            fourth();
            break;
    }
}
'''

EDITS = [
    ("            }\n            break;\n        case 2:", "            }\n            after();\n            break;\n        case 2:"),
    ("goto block_2;\n                }\n                v = other();", "fifth();\n                }\n                v = other();"),
    ("                v = other();\n                goto block_1;\n", "                v = other();\n"),
    ("            if (a != 0) {\n                if (b == 0) {\n                    goto block_2;\n                }\n                v = other();\n                goto block_1;\n            }\n",
     "            if (a != 0) {\n                fifth();\n            }\n"),
    ("block_1:\n                    if (v == 0) {\n                        goto block_2;\n                    }", "block_1:\n                    if (v == 0 && a) {\n                        goto block_2;\n                    }"),
    ("block_1:\n                    if (v == 0) {\n                        goto block_2;\n                    }", "block_1:\n                    other_thing();"),
    ("block_1:\n                    if (v == 0) {\n                        goto block_2;\n                    }", "block_1:\n                    if (v != 3) {\n                        goto block_2;\n                    }"),
    ("block_1:\n                    if (v == 0) {\n                        goto block_2;\n                    }", "block_1:\n                    if (!(v)) {\n                        goto block_2;\n                    }"),
    ("block_1:\n                    if (v == 0) {\n                        goto block_2;\n                    }", "block_1:"),
    ("block_2:\n                    third(r);", "block_2:"),
    ("                    third(r);", "                    third(r);\n                    more();"),
    ("            break;\n        case 3:", "            return;\n        case 3:"),
    ("            fourth();\n            break;\n", "            fourth();\n"),
    ("            fourth();\n            break;\n", "            goto block_2;\n"),
    ("        case 3:", "        default:"),
    ("        case 3:", "        case 3:\n            goto block_1;\n        case 4:"),
    ("switch (k)", "while (k)"),
    ("                } else {\n                    r = second();", "                } else if (a) {\n                    r = second();"),
    ("block_2", "public"),
    ("block_1", "case_x"),
    ("\n    {\n        case 1:", " {\n        case 1:"),
    ("    }\n}\n", "    }\n    done:\n}\n"),
]


def args(rng):
    return [mutate(rng, SOURCE, EDITS, (0, 0, 0, 1, 1, 2)), rng.choice(["f"] * 25 + ["g"])]


FUNCTIONS = {"nested_join_hoist_repairs.variants": args}
