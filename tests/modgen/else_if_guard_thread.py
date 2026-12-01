"""Generators for else_if_guard_thread (tests/module_diff.py): `else if` chains whose arms open with the same test, with locals
aliasing a global, effects in later tests, stored globals, and comments hiding terms."""


def args(rng):
    first = rng.choice(["P[0] == g", "P[0] == G", "g == P[0]", "(P[0] == g)", "P[0]==G", "P[0] == 4", "P[0] != g"])
    arms = []
    for k in range(rng.randint(1, 4)):
        lead = first if rng.random() < .85 else rng.choice(["P[0] == H", "P[1] == g"])
        rest = rng.choice(["P[1] == 2", "P[1] == 3", "h() == 3", "q++ < 2", "P[2] = 1", "P[1] >= 2", "(P[1] == 5)", "sizeof(P) == 4", "x"])
        cond = f"{lead} && {rest}" if rng.random() < .93 else rng.choice([lead, f"{lead} || {rest}", f"{lead} && {rest} && P[3]", f"({lead}) && {rest}"])
        if rng.random() < .04:
            cond = cond.replace("&&", "&& /* a || b */", 1)
        arms.append(f"{{\n        r = {k + 2};\n    }}")
        arms[-1] = (cond, arms[-1])
    text = "    if (H != 5) {\n        r = 1;\n    }"
    for cond, body in arms:
        text += f" else if ({cond}) {body}"
    text += rng.choice([" else {\n        r = 9;\n    }", " else r = 9;", " else if (z) {\n        r = 8;\n    }", " else if (z) r = 7; else r = 6;", "", " else { }"])
    text += "\n"
    pre = rng.choice(["    r = 0;\n    g = G;\n"] * 8 + ["    r = 0;\n    g = G;\n    G = 1;\n", "    r = 0;\n    g = P[0];\n", "    r = 0;\n    g = G;\n    g = H;\n", "    r = 0;\n    g = G[2];\n"])
    decl = rng.choice(["extern signed char P[];\nextern signed char G;\nextern signed char H;\n"] * 4 + ["extern signed char P[];\n", ""])
    src = f"{decl}int f(void)\n{{\n    int r;\n    int g;\n{pre}{text}    return r;\n}}\n"
    if rng.random() < .05:
        src = src.replace("r = 0;", "r = 0; chain_done: ;")
    if rng.random() < .25:
        src = src.rstrip("\n")
    return [src, rng.choice(["f"] * 40 + ["z"])]


FUNCTIONS = {"else_if_guard_thread.variants": args}
