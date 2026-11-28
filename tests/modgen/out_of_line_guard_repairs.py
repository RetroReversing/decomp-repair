"""Generators for out_of_line_guard_repairs: a failure arm `{ action; goto L; }` before a shared `L:` cleanup, with hostile variations."""

ACTIONS = ["state = 0;", "state = 0;", "err = -1;", "*p = 2;", "x == 1;", "count++;", "int state = 0;", "call();", "a = b = 3;", "s.x = 1;", "ready = 1;"]
MIDDLE = ["work();", "work();", "    if (a) { b(); }", "x = y;", "x = y;\n    z = w;", "int tmp = 1;", "goto done;", "return 3;", "switch (a) { case 1: break; }",
          "{", "struct S s;", "// c\n    run();", "for (;;) { x(); }"]


def args(rng):
    name = rng.choice(["f"] * 12 + ["g"])
    label = rng.choice(["clean", "clean", "out", "fail"])
    lead = rng.choice(["", "", "    stuff();\n", "    int q;\n", "    for (;;) {}\n", "    if (z) return;\n", "    q = 1;\n"])
    arm = rng.choice(["", "", "", "", " else { x = 1; }"])
    action = rng.choice(ACTIONS)
    gt = label if rng.random() < .93 else "other"
    middle = "\n    ".join(rng.choice(MIDDLE) for _ in range(rng.randint(0, 3))) if rng.random() < .3 else "work();"
    clabel = label if rng.random() < .95 else "other"
    labels = f"{clabel}:\n    pending = 0;\n" + (f"{label}:\n" if rng.random() < .05 else "")
    pre = rng.choice(["", "", "", "", "", "#define work() w()\n", "#pragma once\n", "#define X 1\n", "/* asm */\n"])
    src = f"{pre}void {name}(int fail) {{\n{lead}    if (fail) {{ {action} goto {gt}; }}{arm}\n    {middle}\n{labels}}}\n"
    header = rng.choice(["", "", "", "extern int x;", "#define work2 1", "class Z;"])
    return [src, name if rng.random() < .95 else "h"] + ([header] if rng.random() < .5 else [])


FUNCTIONS = {"out_of_line_guard_repairs.variants": args}
