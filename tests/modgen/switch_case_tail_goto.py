"""Generators for switch_case_tail_goto (tests/module_diff.py): switch cases whose last statement repeats another case group's body."""


def args(rng):
    ind = rng.choice(["    ", "  ", "\t"])
    tail = rng.choice(["kind = 1;", "kind = 1;", "kind  =  1;", "k++;", "g(2);"])
    cases = []
    n = rng.randint(2, 5)
    for k in range(n):
        lead = rng.choice(["mode = 5;", "flags |= 0x1000;", "", "x = y;", "if (a) { b = 1; }"])
        kind = rng.random()
        label = rng.choice([f"case {k}:", f"case {k}: case {k + 10}:", "default:", f"case {k}:\n{ind}{ind}L{k}:"])
        if kind < .6:
            cases.append(f"{ind}{label} {lead} {tail} break;")
        elif kind < .8:
            cases.append(f"{ind}{label} {tail} break;")
        elif kind < .9:
            cases.append(f"{ind}{label}\n{ind}{ind}{lead}\n{ind}{ind}{tail}\n{ind}{ind}break;")
        else:
            cases.append(f"{ind}{label} return;")
    if rng.random() < .5:
        cases.append(f"{ind}case 99: {tail} break;")
    body = "\n".join(cases)
    outer = rng.choice(["", "", "    shared_tail = 0;\n"])
    inner = ""
    if rng.random() < .2:
        inner = "    switch (y) {\n    case 1: z = 1; break;\n    case 2: z = 1; break;\n    }\n"
    src = f"void f(s32 x, s32 y) {{\n{outer}    switch (x) {{\n{body}\n    }}\n{inner}}}\n"
    return [src, rng.choice(["f"] * 14 + ["zz"]), ""]


FUNCTIONS = {"switch_case_tail_goto.variants": args}
