"""Generators for case_head_empty_loop (tests/module_diff.py)."""
from .wave3_m_common import func

VALUES = ["1", "2", "0x3", "3", "0", "4", "1", "3", "1"]
RARE = ["010"]
STMTS = ["draw_background(gfxp);", "x = 1;", "switch (menu_row) {\n        case 1:\n            y = 2;\n            break;\n        }", "if (a == 3) { b(); }",
         "foo(0x3);", "break;", "do { } while (0);", "f(1.5);", "t = tab.1;", "x = 12;"]


def variants(rng):
    ind = rng.choice(["    ", "    ", "\t", ""])
    arms = []
    for _ in range(rng.randint(0, 5)):
        v = rng.choice(RARE if rng.random() < .02 else VALUES)
        head = f"{ind}case {v}:" + rng.choice(["\n", "\n", " \n", "\n\n"])
        if rng.random() < .1:
            head = f"{ind}default:\n"
        stmts = "".join(f"{ind}    {rng.choice(STMTS)}\n" for _ in range(rng.randint(0, 3)))
        arms.append(head + stmts)
    body = f"    switch (obj->state) {{\n" + "".join(arms) + "    }"
    if rng.random() < .3:
        body = "    if (a) {\n" + body + "\n    }\n    else {\n" + body + "\n    }"
    if rng.random() < .1:
        body = body[:-1]
    src = func(rng, body)
    return [src, "func_80001234" if rng.random() < .95 else "nothere"]


FUNCTIONS = {"case_head_empty_loop.variants": variants, "case_head_empty_loop.rewrites": variants}
