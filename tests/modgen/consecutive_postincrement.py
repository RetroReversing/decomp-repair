"""Generators for consecutive_postincrement (tests/module_diff.py): runs of `p[0] .. p[n-1]` accesses and a step, intact and broken."""


def run(rng, p, n):
    ops = []
    for i in range(n):
        ops.append(rng.choice([f"out->a{i} = {p}[{i}];", f"{p}[{i}] = v{i};", f"x{i} = {p}[ {i} ];", f"y = *{p};" if i == 0 else f"y = {p}[{i}];",
                               f"*{p} = z;" if i == 0 else f"{p}[{i}] = z;"]))
    r = rng.random()
    if r < .08 and n > 1:
        k = rng.randrange(n)
        ops[k] = rng.choice([f"call({p}[{k}], {p}[{k}]);", f"t = {p}[{k}] + 1;", f"{p}[{k}] += 1;", f"g({p});", f"t = {p}[{k}];  other();"])
    elif r < .12 and n > 1:
        ops.insert(rng.randrange(n), "w = 3;")
    elif r < .15 and n > 1:
        ops[0], ops[1] = ops[1], ops[0]
    elif r < .18:
        ops[0] = f"x = &{p}[0];"
    elif r < .2:
        ops[0] = f"x = *{p}++;"
    return ops


def source(rng):
    p = rng.choice(["e", "p", "cur", "q"])
    parts = []
    for _ in range(rng.randint(1, 3)):
        n = rng.randint(1, 4) if rng.random() < .9 else rng.randint(5, 10)
        ops = run(rng, p, n)
        step = rng.choice([f"{p} += {n};"] * 6 + [f"{p} = {p} + {n};", f"{p} += {n + 1};", f"{p}++;", f"{p} += 0{n};", f"{p} += 0;", f"{p} = {p} + 1;"])
        if rng.random() < .05:
            step = f"if (z) {p} += {n};"
        parts.append("\n    ".join(ops) + rng.choice(["\n    ", " ", "\n"]) + step)
    if rng.random() < .1:
        parts.append(f"h(&{p});")
    pre = rng.choice(["", "", "int z;\n", "#define K 1\n"])
    return pre + "void f(u8 *" + p + ") {\n    " + "\n    ".join(parts) + "\n}" + rng.choice(["", "\n"])


def args(rng):
    return [source(rng), rng.choice(["f"] * 9 + ["g"])]


FUNCTIONS = {"consecutive_postincrement.variants": args}
