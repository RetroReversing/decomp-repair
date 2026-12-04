"""Generators for branch_value_run_sink (tests/module_diff.py): both arms of an if set a value, a run of stores uses it after."""
from . import common


def arm(rng, var, lit):
    pre = rng.choice(["", "", "    a = 1;\n", "        y = foo(1);\n"])
    asg = rng.choice([f"{var} = {lit};", f"{var} = {lit};", f"{var} = other;", f"{var} = {var} + 1;"])
    post = rng.choice(["", "", f"\n        voice->level = {var};", "\n        z = 2;", f"\n        w = {var} + 1;"])
    return f"        {pre.strip()}\n        {asg}{post}\n" if pre.strip() else f"        {asg}{post}\n"


def source(rng, name):
    var = rng.choice(["v", "v", "temp"])
    l1 = rng.choice(["0x1199", "5", "-3", "k"])
    l2 = rng.choice(["0x1000", "7", "k"])
    n = rng.choice([1, 2, 3, 3])
    stores = "\n".join(rng.choice([f"    voice->level = {var};", f"    voice->vol = {var};", f"    x = {var} + 1;", f"    g({var});"]) for _ in range(n))
    if rng.random() < .1:
        stores += "\n    goto out;"
    decl = rng.choice([f"    s32 {var};", f"    s32 {var} = 4;", "    s32 k = 6;", f"    s32 {var};\n    s32 k = 6;", ""])
    after = rng.choice(["", "", f"\n    return {var};", f"\n    {var} = 0;", "\n    return 0;"])
    s = (f"void {name}(s32 kind) {{\n{decl}\n    if (kind == 2) {{\n{arm(rng, var, l1)}    }} else {{\n{arm(rng, var, l2)}    }}\n{stores}{after}\n}}\n")
    if rng.random() < .35:
        s = s.replace("\n}\n", "\n    if (kind == 3) {\n" + arm(rng, var, l1) + "    } else {\n" + arm(rng, var, l2) + "    }\n" + stores + "\n}\n")
    return s


def args(rng):
    name = rng.choice(["func_80001234", "foo"])
    return [source(rng, name if rng.random() < .96 else "other"), name]


FUNCTIONS = {"branch_value_run_sink.variants": args}
