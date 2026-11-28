"""Generators for switch_range_trim (tests/module_diff.py): a switch with a run of empty case labels before `default:` and an sltiu range check."""


def labels(rng, lo, hi):
    vals = list(range(lo, hi + 1))
    fmt = rng.choice(["{}", "{}", "0x{:x}", "{}"])
    return "".join(f"    case {fmt.format(v) if fmt != '{}' else v}:\n" for v in vals)


def source(rng):
    sw = rng.choice(["switch (x)", "switch(x)", "switch (a + b)"])
    low_arms = rng.sample(range(2, 12), rng.randint(1, 3))
    arms = "".join(f"    case {v}:\n        g({v});\n        break;\n" for v in sorted(low_arms))
    run_lo = rng.choice([0, 0, 1, 20, 45])
    run_hi = run_lo + rng.randint(0, 6)
    run = labels(rng, run_lo, run_hi)
    if rng.random() < .1:
        run = run.replace("case 0:", "case 01:")
    if rng.random() < .08:
        run = run.replace("case", "case -", 1)
    dflt = rng.choice(["    default:\n        break;\n", "    default :\n        h();\n"])
    after = rng.choice(["", "", "    case 3:\n        g(3);\n        break;\n"])
    inner = arms + after + (run if rng.random() > .1 else "        g(0);\n" + run) + dflt
    second = ""
    if rng.random() < .3:
        second = "    switch (y) {\n    case 1:\n        g(1);\n        break;\n    default:\n        break;\n    }\n"
    return "void f(int x) {\n    " + sw + " {\n" + inner + "    }\n" + second + "}" + rng.choice(["", "\n"])


def asm(rng):
    lo = rng.choice([2, 2, 0, 1])
    count = rng.choice([0x2b, 0x0a, 5, 0x33, 12, 3])
    lines = []
    if lo:
        lines.append(f"addiu $v1, $v0, -{lo}")
    lines.append(f"sltiu $v0, $v1, 0x{count:x}")
    lines.append("beqz $v0, .L1")
    out = "\n".join(lines) + "\n"
    r = rng.random()
    if r < .1:
        return ""
    if r < .3:
        out += "sltiu $v0, $v1, 0x6\n"
    if r < .35:
        out = out.replace("0x", "0x0", 1) if False else out
    return out


def variants(rng):
    return [source(rng), rng.choice(["f"] * 9 + ["g"]), asm(rng)]


FUNCTIONS = {"switch_range_trim.variants": variants}
