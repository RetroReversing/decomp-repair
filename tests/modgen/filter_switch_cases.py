"""Generators for filter_switch_cases (tests/module_diff.py): an `if` with an empty switch in one arm, jump tables with two destinations."""


def args(rng):
    ind = rng.choice(["    ", "  ", ""])
    sw = f"switch (id{rng.choice(['', ' + 1'])});"
    a = f"{{\n{ind}    {sw}\n{ind}}}"
    b = f"{{\n{ind}    rest();\n{ind}}}"
    first, second = (a, b) if rng.random() < .6 else (b, a)
    if rng.random() < .05:
        second = "rest();"
    tail = rng.choice(["", "", "\n    return;\n", "\n    return;\n    rest();\n"])
    wrap = rng.random()
    cond = rng.choice(["busy != 0", "busy", "a && (b)"])
    stmt = f"if ({cond}) {first} else {second}"
    if wrap < .15:
        stmt = f"while (n) {{\n    {stmt}\n}}"
    elif wrap < .2:
        stmt = f"else {stmt}"
    elif wrap < .25:
        stmt = f"x = 1; {stmt}"
    ret = rng.choice(["void", "void", "void", "int"])
    src = f"{ret} f(s32 id, s32 busy) {{\n    {stmt}{tail}\n}}\n"
    tables = []
    for _ in range(rng.choice([0, 1, 1, 2])):
        n = rng.randint(1, 14)
        dests = rng.sample([0x80001000, 0x80001010, 0x80001020], rng.choice([2, 2, 2, 3, 1]))
        tables.append((rng.choice([0, 1, 5, -2, 10]), [rng.choice(dests) for _ in range(n)]))
    return [src, rng.choice(["f"] * 9 + ["g"]), tables]


FUNCTIONS = {"filter_switch_cases.variants": args}
