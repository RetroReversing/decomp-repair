"""Generators for assignment_guard_sink: `found = NULL; if (limit >= key) { ...; continue; }` blocks inside loops and else arms."""
from . import common

NAMES = ["f", "func_80001234", "foo"]
ASSIGNS = ["found = NULL;", "found = 0;", "found = ((void *)0);", "found = key + 1;", "found == 3;", "return = 5;", "else = 1;", "n = a.b;", "found = x;"]
GUARDS = ["if (limit >= key) {\n            next = next->link;\n            if (next) continue;\n        }",
          "if (limit >= key) { continue; }",
          "if (found) { continue; }",
          "if (limit >= key) { next = 0; }",
          "if (limit >= key) { continue; } else { x = 1; }",
          "if (limit >= key) { continue; }\n        y = 2;",
          "if (limit >= key) { while (a) { continue; } }",
          "if (g(limit) >= key) { if (k) continue; }"]


def block(rng):
    lines = []
    for _ in range(rng.randint(1, 3)):
        if rng.random() < .75:
            lines.append("        " + rng.choice(ASSIGNS) + rng.choice(["", " ", "\n"]))
            lines.append("        " + rng.choice(GUARDS))
        else:
            lines.append("        " + common.c_text(rng, 4))
    return "\n".join(lines)


def source(rng, name):
    pre = rng.choice(["    int found;\n", "", "    x = 1;\n"])
    arms = rng.choice(["    else {\n%s\n    }", "    while (1) {\n%s\n    }", "    {\n%s\n    }", "%s"]) % block(rng)
    return f"void {name}(void) {{\n{pre}{arms}\n}}\n"


def args(rng):
    name = rng.choice(NAMES)
    src = source(rng, name if rng.random() < .94 else "other")
    if rng.random() < .1:
        src = src.replace("\n        found", "\nfound", 1)
    return [src, name]


FUNCTIONS = {"assignment_guard_sink.variants": args}
