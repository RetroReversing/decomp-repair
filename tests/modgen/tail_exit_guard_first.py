"""Generators for tail_exit_guard_first (tests/module_diff.py): `if (C) { WORK; return X; } FAIL; return Y;` tails."""


def args(rng):
    kind = rng.choice(["int *", "void", "int"])
    ret = {"int *": "list", "void": "", "int": "0"}[kind]
    retv = (" " + ret) if ret else ""
    cond = rng.choice(["index < slots", "x", "!x", "a == b", "a && b", "p->n > 2", "(x)", "x < 3 || y"])
    work = [rng.choice(["*list++ = 1;", "*loaded = 1;", "work(x);", "count += 2;", "int tag = index;", "s32 *q = list;", "goto done;", "loop:", "if (a) { b(); }"])
            for _ in range(rng.randint(0, 3))]
    fail = [rng.choice(["*loaded = 0;", "count = 0;", "clear(x);", "int z = 0;", "if (z) { y(); }", "else { y(); }", "z = 1;", "done:"])
            for _ in range(rng.choice([0, 1, 1, 2, 3]))]
    ind = rng.choice(["    ", "  ", "\t"])
    lines = [f"{kind}load(int *list, unsigned index, int *loaded) {{"] if kind.endswith("*") else [f"{kind} load(int *list, unsigned index, int *loaded) {{"]
    if rng.random() < .6:
        lines += [f"{ind}if (index >= limit) {{", f"{ind}{ind}return{retv};", f"{ind}}}"]
    lines += [f"{ind}if ({cond}) {{"] + [ind + ind + w for w in work] + [f"{ind}{ind}return{retv};", f"{ind}}}"]
    lines += [ind + f for f in fail]
    if rng.random() < .93:
        lines += [f"{ind}return{retv};"]
    lines += ["}"]
    src = "\n".join(lines) + "\n"
    if rng.random() < .05:
        src = src.replace("return", "return 1 +", 1)
    return [src, rng.choice(["load"] * 30 + ["none"])]


FUNCTIONS = {"tail_exit_guard_first.variants": args}
