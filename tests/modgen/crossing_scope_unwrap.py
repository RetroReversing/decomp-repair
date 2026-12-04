"""Generators for crossing_scope_unwrap (tests/module_diff.py): do/while(0) wrappers holding labels and gotos, with decoys that must stay."""


def wrapper(rng):
    inner = rng.choice(["scan: id = f(x);\n        if (id) goto advance;", "goto out;", "lbl: h(1);", "x = 1; goto scan;", "k(2);", "default: goto out;",
                        "case 1: goto out;", "if (c) { break; } goto out;", "s32 z; goto out;", "while (c) { continue; }", "a: b: h(0);", "q = 1 ? x : y; goto out;"])
    return f"    do {{\n        {inner}\n    }} while (0);\n"


def args(rng):
    body = "".join(rng.choice([wrapper(rng), "    h(1);\n", "    if (c) goto out;\n", "    entry = base;\n"]) for _ in range(rng.randint(0, 4)))
    if rng.random() < .2:
        body = body.replace("    do {", "    do { do {", 1).replace("    } while (0);", "    } while (0); } while (0);", 1)
    src = f"void f(void)\n{{\n    s32 x;\n{body}out:\n    done();\n}}\n"
    if rng.random() < .05:
        src = "#define X 1\n" + src
    return [src, rng.choice(["f"] * 19 + ["other"])]


FUNCTIONS = {"crossing_scope_unwrap.variants": args}
