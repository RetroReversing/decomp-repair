"""Generators for goto_tail_order_repairs (tests/module_diff.py): switch arms that end in two stores and a shared `goto`."""
from . import common

LHS = ["ptr", "v", "x", "r", "w", "ptr ", "state->slot", "a[1]", "y = z"]
RHS = ["state->slot", "4", "v", "ptr", "func(1)", "x + 1", "0", "w"]


def arm(rng, label, first, second, n):
    pre = rng.choice([f"call{n}(a);", "", "x = 9;", "if (p) { q(); }"])
    sep = rng.choice(["\n        ", "\n    ", "\n"])
    body = f"{first[0]} = {first[1]};{sep}{second[0]} = {second[1]};"
    if rng.random() < .1:
        body = f"{first[0]} = {first[1]}; {second[0]} = {second[1]};"
    ind = rng.choice(["        ", "    ", "\t", ""])
    goto = rng.choice([f"goto {label};", f"goto  {label} ;", f"{{ goto {label}; }}"]) if rng.random() < .93 else f"goto {label}; // c"
    return f"    case {n}:\n{ind}{pre}\n{ind}{body}\n{ind}{goto}\n"


def source(rng):
    base = (rng.choice(LHS[:5]), rng.choice(RHS)), (rng.choice(LHS[:5] if rng.random() < .95 else LHS), rng.choice(RHS))
    label = rng.choice(["block_9", "L1"])
    arms = []
    for n in range(rng.randint(1, 6)):
        f, s = base
        if rng.random() < .15:
            f = (rng.choice(LHS[:5]), rng.choice(RHS))
        if rng.random() < .1:
            s = (rng.choice(LHS[:5]), rng.choice(RHS))
        arms.append(arm(rng, label if rng.random() < .93 else "other", f, s, n))
    pre = rng.choice(["", "/* goto x; */\n", "#if 1\n#endif\n"])
    stub = rng.choice([f"    {label}:\n    *(ptr + 0x7A) = v;\n", f"    {label}:\n", ""])
    return f"{pre}void foo(s32 a) {{\n    switch (a) {{\n" + "".join(arms) + f"    }}\n{stub}}}\n"


def variants(rng):
    return [source(rng), "foo" if rng.random() < .97 else "bar"]


FUNCTIONS = {"goto_tail_order_repairs.variants": variants}
