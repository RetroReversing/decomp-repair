"""Generators for loop_condition_literal_local: do-while and while loops comparing with literals."""
from . import common

LITS = ["0xFFFF", "-1", "5", "0", "00", "0x8000", "0x7FFF", "-0x8000", "100000", "0xFFFFFFFF", "0x80000000", "- 3", "017", "09", "7u",
        "0xFFul", "-40000", "1.5", "0X1f"]


def loop(rng):
    lit = rng.choice(LITS)
    op = rng.choice(["!=", "==", "<"])
    cond = rng.choice([f"list[j] {op} {lit}", f"*p {op} {lit}", f"a {op} {lit} && b {op} {rng.choice(LITS)}"])
    kind = rng.choice(["do", "while", "while", "dow"])
    if kind == "do":
        return f"    do {{\n        j++;\n    }} while ({cond});\n"
    if kind == "dow":
        return f"    do {{\n        j++;\n    }}\n    while ({cond});\n"
    return f"    while ({cond}) {{\n        j++;\n    }}\n"


def variants(rng):
    body = ""
    for _ in range(rng.randint(0, 3)):
        pre = rng.choice(["    j = i;\n", "    if (c)\n", "    {\n", "    x:\n", "    else\n", "    for (;;) {\n"])
        body += pre + loop(rng) + ("    }\n" if pre.endswith("{\n") else "")
    src = "void f(u16 *list, int i)\n{\n    int j;\n" + body + "}\n"
    if rng.random() < .15:
        src = src.replace("int j;", "int j;\n    int loop_literal0;")
    if rng.random() < .05:
        src += common.c_text(rng, 4)
    header = rng.choice(["typedef unsigned short u16;", "typedef short s16;", "", "typedef unsigned short u16; typedef short s16;"])
    return [src, rng.choice(["f"] * 12 + ["h"]), header]


FUNCTIONS = {"loop_condition_literal_local.variants": variants}
