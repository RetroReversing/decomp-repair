"""Generators for default_alias_label_reset (tests/module_diff.py): switches with runs of empty `case N:` labels before `default:`."""
NAME = "run"


def variants(rng):
    arms = []
    nums = rng.sample(range(0, 12), rng.randint(0, 4))
    for n in nums:
        arms.append(f"    case {rng.choice([n, hex(n)])}:\n        use({n});\n        break;\n")
    run = ""
    for n in rng.sample(range(0, 14), rng.randint(1, 3)):
        run += f"    case {rng.choice([n, hex(n), '0' + str(n) if n and rng.random() < .05 else n])}:" + rng.choice(["", " ", "  "]) + "\n" + rng.choice(["", "\n", "\n"])
    pos = len(arms) if rng.random() < .9 else rng.randint(0, len(arms))
    arms.insert(pos, run)
    indent = rng.choice(["    ", "", "\t"])
    arms.append(f"{indent}default:\n        use(0);\n        break;\n")
    body = "".join(arms)
    sw = f"    switch (gMode) {{\n{body}    }}\n"
    if rng.random() < .15:
        sw = sw.replace("use(0);", "switch (x) {\n case 1: case 2: default: f();\n }")
    if rng.random() < .1:
        sw += "    switch (gOther) {\n    case 3:\n    case 4:\n    case 6:\n    default:\n        g();\n    }\n"
    src = "extern int gMode;\nvoid " + NAME + "(void)\n{\n" + sw + "}\n"
    return [src, NAME if rng.random() < .95 else "other"]


FUNCTIONS = {"default_alias_label_reset.variants": variants}
