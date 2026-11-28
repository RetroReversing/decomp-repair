"""Generators for skip_join_loop_wrapper (tests/module_diff.py): do { if (c) { BODY } i++; } while (n); loops, some with identical-arm guards."""

STEPS = ["i++;", "++i;", "i += 1;", "i = i + 1;", "i--;", "i += 2;", "p = q + 1;", "f();"]
CONDS = ["a[i] != 0", "x < y", "(s8) t", "p == q", "a & 1", "!z", "x >= 3 && y"]


def body(rng, ind):
    kind = rng.random()
    if kind < .15:
        return f"{ind}    if (t) {{\n{ind}        g();\n{ind}    }} else {{\n{ind}        g();\n{ind}    }}\n"
    extra = rng.choice(["", "", "", f"{ind}    break;\n", f"{ind}    goto out;\n", f"{ind}    continue;\n"])
    return f"{ind}    x = i * 2;\n{ind}    a[i] = x;\n{extra}"


def loop(rng, ind):
    cond = rng.choice(CONDS)
    step = rng.choice(STEPS)
    guard = ""
    if rng.random() < .3:
        guard = f"{ind}    if (t) {{\n{ind}        h(1);\n{ind}    }} else {{\n{ind}        h(1);\n{ind}    }}\n"
    ifs = f"{ind}    if ({cond}) {{\n{body(rng, ind + '    ')}{ind}    }}\n"
    if rng.random() < .1:
        ifs = ifs.replace("}\n", "} else { z = 0; }\n", 1) if rng.random() < .5 else f"{ind}    if ({cond}) x = 1;\n"
    return f"{ind}do {{\n{guard}{ifs}{ind}    {step}\n{ind}}} while ({rng.choice(['i < n', 'n--', '(i < n) && k'])});\n"


def args(rng):
    ind = rng.choice(["    ", "  ", "\t"])
    parts = []
    for _ in range(rng.randint(1, 3)):
        parts.append(loop(rng, ind))
        if rng.random() < .3:
            parts.append(f"{ind}x = 0;\n")
    src = "void f(s32 n) {\n" + "".join(parts) + "}\n"
    if rng.random() < .05:
        src = src.replace("i++", "skip_join_1 = 1", 1)
    return [src, rng.choice(["f"] * 14 + ["zz"]), ""]


FUNCTIONS = {"skip_join_loop_wrapper.variants": args}
