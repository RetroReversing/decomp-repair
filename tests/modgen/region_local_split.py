"""Generators for region_local_split (tests/module_diff.py): m2c state machines, a scratch local reused by goto ladders in a switch."""
from . import common

NAMES = ["func_80001234", "foo", "bar"]


def source(rng, name):
    var = rng.choice(["var_v0", "mode", "t"])
    kind = rng.choice(["s32", "u32", "int", "unsigned int", "register s32", "volatile s32", "f32", "u8 *", "float"])
    decls = [f"    {kind} {var};", "    s32 other;"]
    if rng.random() < .15:
        decls.append(f"    s32 {var}_2;")
    cases = []
    labels = []
    for r in range(rng.randint(1, 4)):
        lab = f"mark_{r}"
        labels.append(lab)
        ls = []
        ls.append(f"    case {r}:")
        ls.append(rng.choice([f"        {var} = {r};", f"        {var} = 0x84;", f"        other = {var} + 1;", f"        if ({var} == 2) {{ x = 1; }}"]))
        if rng.random() < .5:
            ls.append(f"    {lab}: {var} = 3;")
        if rng.random() < .5:
            ls.append(rng.choice([f"        goto {lab};", f"        goto {rng.choice(labels)};", "        goto save;", f"        {var}++;", f"        p = &{var};"]))
        ls.append(rng.choice(["        break;", "        return 1;", "        return x + 1;", "", "        break ;"]))
        cases.append("\n".join(ls))
    if rng.random() < .3:
        cases.append("    default:\n        x = 0;\n        break;")
    tail = rng.choice(["save:\n    y = 1;", "", "save: z = 2;"])
    sw = "    switch (sel) {\n" + "\n".join(cases) + "\n    }"
    pre = rng.choice(["", "#define X 1\n"]) if rng.random() < .05 else ""
    stray = common.c_text(rng, 3) if rng.random() < .05 else ""
    return f"{pre}s32 {name}(s32 sel) {{\n" + "\n".join(decls) + f"\n{sw}\n{tail}\n{stray}\n}}\n"


def args(rng):
    name = rng.choice(NAMES)
    return [source(rng, name if rng.random() < .95 else "other"), name]


FUNCTIONS = {"region_local_split.variants": args}
