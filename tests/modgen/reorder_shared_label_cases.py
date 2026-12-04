"""Generators for reorder_shared_label_cases: a switch with braced break cases and a goto into a labeled block of another."""


def args(rng):
    n = rng.randint(2, 9)
    vals = rng.sample(range(0x10, 0xb0, 0x10), n)
    cases = []
    labelled = rng.randrange(n)
    for i, v in enumerate(vals):
        r = rng.random()
        if i == 0 and rng.random() < .9:
            cases.append(f"case {v:#x}: goto shared;")
        elif i == labelled:
            cases.append(f"case {v:#x}: {{\n    if (value) work(); else {{ shared: other(); }}\n}} break;")
        elif r < .7:
            cases.append(f"case {v:#x}: {{ c{i}(); }} break;")
        elif r < .8:
            cases.append(f"case {v:#x}: goto shared;")
        elif r < .87:
            cases.append(f"case {v:#x}: {{ c{i}(); }}")
        elif r < .93:
            cases.append(f"case {v:#x}: c{i}(); break;")
        else:
            cases.append(f"case {v} :\n{{ c{i}(); }}\n break ;")
    tail = rng.choice(["default: break;"] * 8 + ["case 1: break;", "", "default: { x(); } break;"])
    body = "\n".join(cases) + ("\n" + tail if tail else "")
    pre = rng.choice([""] * 8 + ["    if (value) goto shared;\n", "    NULL;\n"])
    src = f"void f(int op, int value) {{\n{pre}    switch (op) {{\n{body}\n    }}\n}}\n"
    if rng.random() < .1:
        src = src.replace("shared", "done")
    header = rng.choice([""] * 10 + ["#define other() hidden()", "#define NULL ((void *)0)", "#define NULL 0", "#define shared x", "#define __LINE__ 1", "#undef NULL"])
    if rng.random() < .1:
        src = src.replace("other();", "other(NULL);")
    return [src, "f" if rng.random() < .97 else "g", header]


FUNCTIONS = {"reorder_shared_label_cases.variants": args}
