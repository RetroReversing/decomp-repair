"""Generators for goto_selector_call_split (tests/module_diff.py): the tests' entity update and banner, mutated."""
from .common import mutate

SOURCE = """void f(void *arg0) {
    M2C_UNK var_a2;

    if (D_two != 0) {
        if (D_a != 0) {
            var_a2 = 0xCA;
            goto block_22;
        }
        if (D_b != 0) {
            g(arg0, 0xC8, 0xCB);
            if (D_c == 0) {
                var_a2 = 0xCC;
                goto block_22;
            }
        }
    } else {
        var_a2 = 0xC8;
block_22:
        g(arg0, 0xC8, var_a2);
    }
    h(arg0);
}
"""

TAIL = '''void banner(s32 arg0) {
    s32 var_a1;

    if (two == 0) {
        format(arg0);
        var_a1 = 0x7D;
        goto block_9;
    }
    if (won != 0) {
        draw(arg0, 0x50, 1);
        return;
    }
    if (many != 0) {
        format(1);
        var_a1 = 0x5F;
block_9:
        draw(arg0, var_a1, 1);
    }
}
'''

EDITS_F = [
    ("        if (D_b != 0) {", "        D_d = 1;\n        if (D_b != 0) {"),
    ("h(arg0);", "h(var_a2);"),
    ("                goto block_22;\n            }\n        }\n", "                goto block_22;\n            }\n            k();\n        }\n"),
    ("        }\n    } else {\n", "        }\n        k();\n    } else {\n"),
    ("    h(arg0);", "    if (D_e) {\n        var_a2 = 1;\n        goto block_22;\n    }\n    h(arg0);"),
    ("            var_a2 = 0xCA;\n", "            D_x = 1;\n            var_a2 = 0xCA;\n"),
    ("            goto block_22;", "            D_x = 1;\n            goto block_22;"),
    ("        if (D_a != 0) {\n            var_a2 = 0xCA;\n            goto block_22;\n        }\n", "        if (D_a != 0) {\n            var_a2 = 0xCA;\n            goto block_22;\n        } else {\n            q();\n        }\n"),
    ("g(arg0, 0xC8, var_a2);", "g(arg0, var_a2, 0xC8);"),
    ("g(arg0, 0xC8, var_a2);", "g(arg0, 0xC8, var_a2 + 1);"),
    ("g(arg0, 0xC8, var_a2);", "g(var_a2, 0xC8, var_a2);"),
    ("var_a2 = 0xC8;", "var_a2 = D_v;"),
    ("var_a2 = 0xC8;", "var_a2 = -4;"),
    ("    M2C_UNK var_a2;\n", ""),
    ("    M2C_UNK var_a2;\n", "    int a;\n    M2C_UNK var_a2;\n"),
    ("if (D_two != 0) {", "if (D_two != 0) { if (D_z) {"),
    ("} else {\n        var_a2", "} else if (D_w) {\n        var_a2"),
    ("block_22:", "block_22::"),
    ("0xCB", "0xCD"),
    ("                var_a2 = 0xCC;\n                goto block_22;", "                var_a2 = 0xCC;\n                goto block_22;\n                k();"),
]
EDITS_T = [
    ("draw(arg0, 0x50, 1);", "draw(arg0, var_a1, 1);"),
    ("draw(arg0, var_a1, 1);\n    }", "draw(arg0, var_a1, 1);\n    }\n    done();"),
    ("void banner", "int banner"),
    ("        format(arg0);\n", "        format(arg0);\n        extra();\n"),
    ("    if (won != 0) {", "    k();\n    if (won != 0) {"),
    ("var_a1 = 0x7D;", "var_a1 = D_q;"),
    ("    s32 var_a1;\n", ""),
    ("        goto block_9;", "        goto block_9;\n        z();"),
    ("block_9:\n", "block_9:\n        w();\n"),
    ("        return;\n", "        goto block_9;\n"),
    ("draw(arg0, var_a1, 1);", "draw(arg0, 1, var_a1);"),
]


def args(rng):
    if rng.random() < .55:
        src, name = mutate(rng, SOURCE, EDITS_F, rounds=(0, 0, 1, 1, 2)), "f"
    else:
        src, name = mutate(rng, TAIL, EDITS_T, rounds=(0, 0, 1, 1, 2)), "banner"
    if rng.random() < .05:
        name = "g"
    return [src, name]


FUNCTIONS = {"goto_selector_call_split.variants": args}
