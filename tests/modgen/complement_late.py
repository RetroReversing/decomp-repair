"""Generators for complement_late: a mask complement hoisted to an arm head, its use later, volatile struct members read plainly."""

IDS = ["inverse", "x", "inv", "t"]


def func(rng):
    x, m, o, y, tmp = rng.sample(["inverse", "mask", "other", "start", "temp", "old", "k"], 5)
    ind = rng.choice(["    ", "\t", "  "])
    form = rng.choice([f"{x} = ~{m};", f"do {{ {x} = ~{m}; }} while (0);", f"{x} = ~ {m};"])
    mid = [f"{tmp} = {o} + {m};"]
    if rng.random() < .85:
        mid.append(f"{o} = {tmp} + 1;")
    if rng.random() < .1:
        mid.append(f"{m} = 3;")
    if rng.random() < .1:
        mid.append("if (c) { z = 1; }")
    if rng.random() < .15:
        mid.append(f"{x} = {x} + 1;")
    use_l, use_r = rng.choice([(tmp, x), (x, tmp), (x, x), (o, x)])
    use = f"{y} = {use_l} {rng.choice(['&', '|', '^', '+'])} {use_r};"
    after = rng.choice(["", f"return {y};", f"{x} = 0;"])
    arm = ["    if (c) {", *[ind + ind + s for s in [form, *mid, use, after] if s], "    }"]
    vol = rng.choice(["", "volatile u32 used;", "volatile unsigned  short used;", "volatile s16 tag;"])
    sdecl = f"struct S {{\n    {vol}\n    u32 other;\n}};\n" if vol else ""
    reads = []
    for _ in range(rng.randint(0, 3)):
        reads.append(ind + rng.choice(["v = D_80[tag].used;", "w = p->used;", "q = a . tag;", "r = b->other;", "v = D_80 [ i ] -> used ;"]))
    body = "\n".join(arm[:2] + reads + arm[2:])
    return f"{sdecl}void f(s32 c) {{\n    u32 {x}, {y};\n{body}\n}}\n", "f"


def args(rng):
    src, name = func(rng)
    return [src, name if rng.random() < .95 else "g"]


def plain_args(rng):
    src, name = func(rng)
    k = rng.random()
    start = None if k < .6 else rng.randint(0, len(src))
    end = None if k < .6 or rng.random() < .3 else rng.randint(0, len(src))
    return [src, name, start, end]


FUNCTIONS = {"complement_late.complement_late": args, "complement_late.plain_reads": plain_args, "complement_late.variants": args}
