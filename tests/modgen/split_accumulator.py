"""Generators for split_accumulator (tests/module_diff.py)."""
from . import common

NAMES = ["load", "func_80007000", "accum"]


def source(rng, name):
    a = rng.choice(["total", "sum", "acc"])
    n_blocks = rng.randint(1, 5)
    decls = [f"    s32 {a};"]
    blocks = []
    for k in range(n_blocks):
        t = a if rng.random() < 0.06 else f"temp_{k}"
        if t != a and rng.random() < 0.92:
            decls.append(f"    s32 {t};")
        op1 = rng.choice(["+", "-"])
        op2 = rng.choice(["+", "-"])
        x = rng.choice(["size", "4", "delta /* c */", "  n  ", t if rng.random() < 0.05 else "step"])
        y = rng.choice(["other", "8", "k /* y */", a if rng.random() < 0.05 else "tail"])
        mid = rng.choice([
            f"        use(({t} + 0xF) >> 4);",
            f"        use(({t} + 0xF) >> 4);",
            f"        use({t});\n        bar({t} + 1);",
            f"        use({t});\n        bar({t} + 1);",
            f"        use({a} + {t});",
            f"        {t}++;",
            f"        ++{t};",
            f"        {t} += 1;",
            f"        take(&{t});",
            f"        if (ok && {t}) {{ work(); }}",
            f"        {{ {t} = {t};",
            "        goto out;",
            "        lbl: work();",
            "        C::x = 1;",
        ])
        blocks.append(f"    if (ready_{k}()) {{\n        {t} = {a} {op1} {x};\n{mid}\n        {a} = {t} {op2} {y};\n    }}")
    later = rng.choice(["", "", "", "", f"    gStart = {a} + temp_0;"])
    if rng.random() < 0.1:
        later += f"\n    {common.c_text(rng, 3)}"
    return (
        f"void {name}(s32 size, s32 other) {{\n"
        + "\n".join(decls)
        + f"\n\n    {a} = gStart;\n"
        + "\n".join(blocks)
        + f"\n{later}\n}}\n"
    )


def args(rng):
    name = rng.choice(NAMES)
    fn = name if rng.random() < 0.93 else "other"
    return [source(rng, fn), name]


FUNCTIONS = {"split_accumulator.variants": args}
