"""Generators for switch_empty_case (tests/module_diff.py): switches with four or more case labels (decimal, hex, negative, leading zero), with and without default, nested switches and fall-through arms."""
NAME = "func_80001234"


def label(rng, v):
    return rng.choice([str(v)] * 6 + [hex(v), f"0X{abs(v):X}" if v >= 0 else str(v), f"0{v}" if 0 < v < 8 and rng.random() < .1 else str(v)])


def switch(rng, depth=0):
    vals = rng.sample(range(-3, 40), rng.choice([2, 3, 4, 4, 5, 6]))
    vals.sort(key=lambda x: rng.random())
    arms = []
    for v in vals:
        arm = rng.choice(["x = 1; break;", "return;", "x = 2;", "continue;", "goto out;", "break;", ""])
        if depth == 0 and rng.random() < .1:
            arm = switch(rng, 1)
        arms.append(f"    case {label(rng, v)}: {arm}")
    if rng.random() < .1:
        arms.append("    case foo: break;")
    default = rng.choice(["    default: y = 2; break;", "    default:", ""] if rng.random() < .6 else [""])
    order = arms[:]
    if default and rng.random() < .5:
        order.insert(rng.randrange(len(order) + 1), default)
    else:
        order.append(default)
    sw = rng.choice(["switch (s) {", "switch ((s)) {", "switch (s) /* c */ {", "switch (s) x {"])
    return sw + "\n" + "\n".join(order) + "\n}"


def args(rng):
    body = "\n".join(switch(rng) for _ in range(rng.choice([1, 1, 1, 2])))
    return [f"void {NAME}(int s) {{\n{body}\n}}\n", NAME if rng.random() < .97 else "zz"]


FUNCTIONS = {"switch_empty_case.variants": args}
