"""Generators for discarded_result_void (tests/module_diff.py): m2c prototypes and calls whose result is dropped or used."""
from . import common

KINDS = ["M2C_UNK", "M2C_UNK32", "s32", "u32", "int", "void", "s16"]
NAMES = ["func_80001000", "func_80002000", "helper", "g"]


def call(rng, n):
    return rng.choice([
        f"    {n}(a);", f"    {n}();", f"    {n} (1, 2);", f"    x = {n}(a);", f"    if ({n}(a)) {{ y = 1; }}", f"    if (c)\n        {n}(a);",
        f"    while (k)\n        {n}(k);", f"    else {n}(a);", f"    do {n}(a); while (0);", f"    return {n}(a);", f"    cb = {n};", f"    ({n})(a);",
        f"    s->{n}(a);", f"    a = b + {n}(a) + 1;", f"    {n}(a)\n", f"    {n}(f(a));", f"    // {n}(a);", f"    switch ({n}(a)) {{}}", f"    for (i = 0; {n}(i); i++)",
    ])


def cases(rng):
    names = rng.sample(NAMES, rng.randint(1, 3))
    lines = []
    for n in names:
        if rng.random() < .93:
            lines.append(rng.choice(["", "extern "]) + f"{rng.choice(KINDS[:5] * 3 + KINDS)} {n}({rng.choice(['', 'void', 'M2C_UNK a', 's32 a, s32 b', 'a'])});")
    lines += ["void f(s32 a) {"]
    for _ in range(rng.randint(1, 6)):
        lines.append(call(rng, rng.choice(names)))
        if rng.random() < .1:
            lines.append(common.c_text(rng, 3))
    lines.append("}")
    header = rng.choice(["", "", "", f"void {names[0]}(void);", "extern int zzz(void);", f"/* {names[-1]} */"])
    return ["\n".join(lines), rng.choice(["f"] * 19 + [names[0]]), header]


FUNCTIONS = {"discarded_result_void.variants": cases}
