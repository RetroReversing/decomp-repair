"""Generators for switch_join_arms: a switch whose arms meet at a shared join block, with optional jump tables."""


def args(rng):
    ind = "    "
    n = rng.randint(2, 6)
    labels = rng.sample(range(0, 0x30), n + 2)
    join_host = rng.randrange(n)
    arms = []
    for i in range(n):
        lab = labels[i]
        lines = [f"case {rng.choice([hex(lab), str(lab)])}:"]
        if rng.random() < .15:
            lines.append(f"case {labels[n + 0] + i}:")
        const = rng.choice(["0x13", "0x21", "7", "'a'", "-3", "5U", "9"])
        if i == join_host:
            lines.append(f"{ind}v = {const};")
            lines.append("join:")
            lines.append(f"{ind}if (t == v) {{")
            lines.append(f"{ind}{ind}case {labels[n]}:")
            if rng.random() < .5:
                lines.append(f"{ind}{ind}case {labels[n + 1]}:")
            lines.append(f"{ind}{ind}return 1;")
            lines.append(f"{ind}}}")
            lines.append(f"{ind}return 0;")
        else:
            kind = rng.random()
            if kind < .6:
                lines.append(f"{ind}v = {const};")
                lines.append(f"{ind}goto join;")
            elif kind < .75:
                lines.append(f"{ind}return 0;")
            elif kind < .85:
                lines.append(f"{ind}break;")
            else:
                lines.append(f"{ind}w = {const};")
                lines.append(f"{ind}goto join;")
        arms.append("\n".join(lines))
    if rng.random() < .6:
        arms.append("default:\n    return 0;")
    if rng.random() < .1:
        arms[0] += "\n    s32 z = 1;"
    switch = "    switch (k) {\n" + "\n".join(arms) + "\n    }\n"
    src = "int func_80001(int k, int t) {\n    int v;\n    int w;\n" + switch + "    return 0;\n}\n"
    if rng.random() < .05:
        src = src.replace("v = ", "__asm__ v = ", 1)
    tables = []
    if rng.random() < .6:
        for _ in range(rng.randint(1, 2)):
            low = rng.choice([0, 0, 1, 4])
            tables.append([low, [rng.choice([0x100, 0x110, 0x120, 0x130, 0x140]) for _ in range(rng.randint(1, 50))]])
    return [src, rng.choice(["func_80001"] * 19 + ["other"]), tables]


FUNCTIONS = {"switch_join_arms.variants": args}
