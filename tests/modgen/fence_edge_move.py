"""Generators for fence_edge_move (tests/module_diff.py): `do { ... } while (0);` fences among plain and control statements."""


def stmt(rng):
    return rng.choice([
        "*((short *) (p + 0x10)) = 0x1000;", "*((short *) (p + 0xE)) = 0x1000;", "*(p + 0x74) = 2;", "g(1);", "x = y + 1;",
        "a[i] = b;", "*((int *) (p + 0x34)) = 0;",
        "int a = 1;", "if (c) g(0);", "if (c) { g(1); } else { g(2); }", "if (c) { break; }", "continue;", "return;",
        "lab: g(2);", "for (i = 0; i < 3; i++) { g(i); }", "while (c) { break; }", "switch (c) { case 1: break; }", "unsigned u;",
        "{ g(3); }", "f(a;", "x = (1;",
    ] if rng.random() < .35 else [
        "*((short *) (p + 0x10)) = 0x1000;", "*((short *) (p + 0xE)) = 0x1000;", "*(p + 0x74) = 2;", "g(1);", "x = y + 1;",
        "a[i] = b;", "*((int *) (p + 0x34)) = 0;", "h(p, 2);", "p->q = 5;",
    ])


def fence(rng):
    inner = rng.choice([" ", "\n        ", "\n    "]).join(stmt(rng) for _ in range(rng.choice([1, 2, 2, 3, 3, 4])))
    latch = rng.choice(["while (0);"] * 12 + ["while (1);", "while(0) ;", "while ( 0 );"])
    return rng.choice([f"do {{ {inner} }} {latch}", f"do {{\n        {inner}\n    }} {latch}", f"do{{ {inner} }}{latch}"])


def args(rng):
    parts = []
    for _ in range(rng.randint(1, 4)):
        parts.append(fence(rng) if rng.random() < .55 else stmt(rng))
    if rng.random() < .15:
        parts.insert(rng.randint(0, len(parts)), rng.choice(["if (c)", "else", "// do { g(1); } while (0);", "#if 0", "/* x; */"]))
    src = "void f(char *p, int c)\n{\n    int x;\n    " + "\n    ".join(parts) + "\n}\n"
    return [src, rng.choice(["f"] * 20 + ["g"])]


FUNCTIONS = {"fence_edge_move.variants": args}
