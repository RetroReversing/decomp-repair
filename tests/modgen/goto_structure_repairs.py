"""Generators for goto_structure_repairs: the module's own test sources (backward loops, forward else, shared tails, nested
entry, a relocated case tail), mutated so every family fires or declines."""
from . import common

C = common.test_constants("goto_structure_repairs")
R = common.test_constants("relocate_shared_case_tail")
SOURCES = [C[k] for k in ("DO_WHILE", "WHILE", "ELSE", "SHARED", "ARM", "NESTED_ENTRY", "FOREVER")] + [R["SOURCE"]]
EDITS = [
    ("goto loop_2;", "goto loop_9;"), ("if (var_v1 < 4) {", "if (var_v1 < 4 && arg1) {"), ("h(arg1);", "h(arg1);\n    goto loop_2;"),
    ("    var_v1 += 1;\n", "    var_v1 += 1;\n    if (arg1) {\n        break;\n    }\n"), ("loop_2:", "loop_2:\n    h(1);"),
    ("        return;\n", "        continue;\n"), ("goto loop_1;", "goto loop_1;\n    goto loop_1;"), ("var_v1 >= 0x20U", "var_v1 >= 0x20U || arg0"),
    ("block_3:", "block_3:\n    sink();"), ("goto block_3;", "goto block_3; goto block_3;"), ("var_v0 = 1;\n", ""), ("var_v0 = g(arg0);", "var_v0 = g(arg0);\n    h();"),
    ("        E = var_v0;\n        return;\n", "        E = var_v0;\n"), ("        E = var_v0;\n        return;\n", "        E = var_v0;\n        break;\n"),
    ("        break;\n", "        goto block_6;\n"), ("case 16:", "case 16:\n        sink();"), ("    B = 0x190;\n", "    B = 0x190;\n    X: ;\n"),
    ("goto block_3;\n    }\n    B = ", "goto block_3;\n    }\n    h(B);\n    B = "), ("if (D == 0x24) {", "if (D == 0x24) {\n        h();"),
    ("    if (held != NULL) {", "    if (held != NULL && arg0) {"), ("held = arg0->x;", "held = arg0->x + 1;"), ("    s32 *held;\n", ""),
    ("    buf = alloc(8, 1);", "    if (arg0) { goto block_3; }\n    buf = alloc(8, 1);"), ("        fill(buf);\n", "        fill(buf);\n        h();\n"),
    ("    } else {\nblock_9:", "    } else {\n        e();\nblock_9:"), ("        goto block_9;\n", ""), ("loop_4:", "loop_4:\n    h();"), ("    goto loop_4;", "    if (x) { goto loop_4; }"),
    ("        goto shared;", "        goto shared; goto shared;"), ("goto done;", "goto shared;"), ("            finish();", "            return;"),
    ("            speed = 0.0f;", "            float speed = 0.0f;"), ("        if (second) {", "        if (second < 0) goto shared;\n        if (second) {"),
    ("        goto done;\n    }", "        update();\n        goto done;\n    }"), ("float speed;", "float speed;\n    int q;"), ("    switch (state) {", "    switch (state) {\n    case 1:\n        q = 3;\n        goto done;"),
    ("report();", "report();\n    goto done;"), ("        if (first) {", "        while (first) {"), ("    case 3:", "    case 3:\n        q = 1;"), ("    done:", "    done2:"),
]


def args(rng):
    src = rng.choice(SOURCES)
    src = common.mutate(rng, src, EDITS, rounds=(0, 0, 1, 1, 2, 3))
    if rng.random() < 0.03:
        src = src.replace("}", "", 1)
    return [src, "f" if rng.random() < 0.97 else "other"]


FUNCTIONS = {"goto_structure_repairs.variants": args}
