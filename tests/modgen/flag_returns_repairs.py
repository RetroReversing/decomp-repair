"""Generators for flag_returns_repairs (tests/module_diff.py)."""
from . import common

NAMES = ["func_80001234", "check", "f"]


def function(rng, name):
    v = rng.choice(["v", "result", "ok"])
    lead = rng.choice(["s32", "int", "register s32", "u8", "unsigned int"])
    ind = rng.choice(["    ", "\t", ""])
    lines = [f"{ind}{lead} {v};"]
    default = rng.choice(["0", "1", "-1", "0x10", "2u"])
    lines.append(f"{ind}{v} = {default};")
    depth = rng.randint(1, 3)
    for _ in range(depth):
        lines.append(f"{ind}if (f() == 0x21) {{")
    for _ in range(rng.randint(0, 2)):
        lines.append(f"{ind}    {rng.choice(['register ', '', ''])}{v} = {rng.choice([default, '1', '5', '0x7'])};")
        if rng.random() < .2:
            lines.append(f"{ind}    g();")
    lines += [f"{ind}}}"] * depth
    if rng.random() < .1:
        lines.insert(rng.randint(1, len(lines)), f"{ind}{v} = {rng.choice(['x', '3'])};")
    if rng.random() < .1:
        lines.append(f"{ind}g();")
    lines.append(f"{ind}return {v if rng.random() < .93 else 'other'};")
    return "%s %s(void) {\n%s\n}\n" % (rng.choice(["s32", "int", "static int"]), name, "\n".join(lines))


def variants(rng):
    name = rng.choice(NAMES)
    parts = [function(rng, n) for n in rng.sample(NAMES, rng.randint(1, 3))]
    if rng.random() < .1:
        parts = [common.c_text(rng, 6)]
    if rng.random() < .8 and name not in "".join(parts):
        parts.append(function(rng, name))
    rng.shuffle(parts)
    return ["\n".join(parts), name]


FUNCTIONS = {"flag_returns_repairs.variants": variants}
