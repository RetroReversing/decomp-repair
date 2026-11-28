"""Generators for call_tail_store_label (tests/module_diff.py): an arm ending call; stores; goto label."""


def stmt(rng):
    return rng.choice(["rec->field = 0.0f;", "var_s6 = var_fs3;", "x = y + 1;", "*p = 3;", "a[i] = b;", "foo(1);",
                       "return;", "q = sizeof(int);", "(*fp)(2);", "lbl2: z = 1;", "r = (f32 *) (p + 4);"])


def source(rng):
    arms = []
    for _ in range(rng.randint(1, 3)):
        call = rng.choice(["requestSound(0xFF);", "(void) bar(1, 2);", "baz();", "x = 1;"])
        stmts = "\n        ".join(stmt(rng) for _ in range(rng.choice([0, 1, 1, 2, 3, 5])))
        target = rng.choice(["join", "join", "done", "nowhere"])
        arms.append(f"    case {len(arms)}:\n        {call}\n        {stmts}\n        goto {target};")
    labels = rng.choice(["join: ;\n", "join:\n    x = 0;\ndone: ;\n", "done:\n", ""])
    if rng.random() < .15:
        labels += "join_tail: ;\n"
    return "void f(int n) {\n    switch (n) {\n" + "\n".join(arms) + "\n    }\n" + labels + "}\n"


def args(rng):
    return [source(rng), rng.choice(["f"] * 9 + ["g"])]


FUNCTIONS = {"call_tail_store_label.variants": args}
