"""Generators for switch_range_repairs (tests/module_diff.py): switches with default arms and a target's `sltiu` range checks."""
NAME = "run"


def asm(rng):
    lines = []
    for _ in range(rng.randint(0, 3)):
        reg = rng.choice(["v0", "v1", "a0"])
        if rng.random() < .8:
            lines.append(f"    addiu ${reg}, $v0, {rng.choice(['-1', '-2', '-0x3', '-007', '2', '0', '-0'])}")
        for _ in range(rng.randint(0, 5)):
            lines.append(rng.choice(["    lw $v0, 0($a0)", "    nop", "    jr $ra"]))
        lines.append(f"    sltiu $v0, ${reg}, {rng.choice(['7', '9', '0xA', '10', '3', '40', '012', '1'])}")
    return "\n".join(lines) + rng.choice(["", "\n"])


def variants(rng):
    cases = rng.sample(range(0, 8), rng.randint(0, 5))
    body = "".join(f"    case {c}:\n        f({c});\n        break;\n" for c in cases)
    default = rng.choice(["    default:\n        break;\n", "\tdefault :\n        break;\n", ""])
    sw = f"    switch (v) {{\n{body}{default}    }}\n"
    if rng.random() < .3:
        sw += sw.replace("(v)", "(w)").replace("case 2", "case 3")
    src = "void " + NAME + "(void)\n{\n" + sw + "}\n"
    a = asm(rng)
    if rng.random() < .85:
        a = a.replace("-007", "-7").replace("012", "10")
    return [src, NAME if rng.random() < .95 else "other", a]


def ranges(rng):
    return [asm(rng)]


FUNCTIONS = {"switch_range_repairs.variants": variants, "switch_range_repairs.ranges": ranges}
