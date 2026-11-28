"""Generators for default_arm_goto: `head = -1; if (id != -1) { lookup(); if (found) head = found->head; }` and near misses."""
NAME = "func_80001234"
GUARDS = ["if (id != -1) {{", "if (id == 0) {{", "if (a->b != NULL) {{", "if (id != x) {{", "if (id) {{", "if ( id  !=  -1 )  {{"]
LAST = ["if (found) head = found->head;", "if (found) {{ head = found->head; }}", "if (found != NULL) {{\n            head = found->head;\n        }}", "head = 3;",
        "if (found) other = 1;", "if (found) head = f(1, 2);", "if (a && b) head += 1;"]
DEFAULTS = ["head = -1;", "head = 0;", "head = NULL;", "head = x.y;", "return = 1;", "else = 2;", "head == 3;", "head = a + 1;"]


def variants(rng):
    lines = []
    lines.append("    " + rng.choice(DEFAULTS) + "\n")
    lines.append("    " + rng.choice(GUARDS).format() + "\n")
    for _ in range(rng.randint(0, 2)):
        lines.append("        " + rng.choice(["lookup(id);", "found = find(id);", "if (q) { z(); }", "head2 = 1;", "use(head);"]) + "\n")
    lines.append("        " + rng.choice(LAST).format() + "\n")
    lines.append("    }\n")
    if rng.random() < .3:
        lines.append("    " + rng.choice(DEFAULTS) + "\n    if (id != -1) {\n        if (found) head = 2;\n    }\n")
    pre = rng.choice(["", "    s32 head;\n", "    foo();\n", "    {\n"])
    post = "    }\n" if pre.strip() == "{" else ""
    extra = rng.choice(["", "", "    __repair_default_head: x();\n", "    asm(\"nop\");\n"])
    head = rng.choice(["void %s(void) {", "s32 %s(void)\n{"]) % NAME
    return [head + "\n" + pre + "".join(lines) + post + extra + "}\n", NAME if rng.random() < .96 else "other"]


FUNCTIONS = {"default_arm_goto.variants": variants}
