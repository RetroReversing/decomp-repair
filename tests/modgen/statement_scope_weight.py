"""Generators for statement_scope_weight: loop bodies with ifs, indexed stores, breaks and labels."""
from . import common

STMTS = [
    "valid[i] = 0;", "loaded[i] = 0;", "loaded[j] += 2;", "slot = i;", "i = slot;", "arr[k] = i;", "valid[i] == 3;",
    "if (valid[i] == 3) { slot = 1; } else { slot = 2; }", "if (i > 7) { return i; }", "if (i) slot = 1; else if (j) slot = 2; else slot = 3;",
    "if (i) { break; }", "if (i) { continue; }", "if (i) { while (j) { j--; break; } }", "if (j) { switch (i) { case 1: break; } }",
    "do { i++; } while (i < 3);", "while (j) { loaded[j] = 0; j--; }", "{ valid[i] = 1; }", "lab: slot = 1;", "if (i) goto lab;",
    "for (k = 0; k < 3; k++) { valid[k] = 0; }", "if (j", "tab[i][j] = 1;", "x = y;", "f(i);",
]


def variants(rng):
    n = rng.randint(1, 5)
    body = "".join("    " + rng.choice(STMTS) + "\n" for _ in range(n))
    head = rng.choice(["for (;;)", "while (i < 9)", "for (i = 0; i < 4; i++)", "do", "while (1)"])
    if head == "do":
        loop = f"  do\n  {{\n{body}  }} while (i);\n"
    else:
        loop = f"  {head}\n  {{\n{body}  }}\n"
    if rng.random() < .1:
        loop = loop.replace("{", "", 1) if rng.random() < .5 else loop[:-3]
    text = f"int f(void)\n{{\n  int i;\n  int j;\n  int k;\n{loop}  return i;\n}}\n"
    if rng.random() < .05:
        text += common.c_text(rng, 4)
    return [text, rng.choice(["f"] * 15 + ["gone"])]


FUNCTIONS = {"statement_scope_weight.variants": variants}
