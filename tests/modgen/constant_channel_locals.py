"""Generators for constant_channel_locals (tests/module_diff.py)."""
from . import common
from .wave3_m_common import func


def variants(rng):
    lines = []
    for _ in range(rng.choice([0, 1, 2])):
        lines.append(rng.choice(["    s32 a;", "    Vtx *v;", "    u8 r;", "    int count;"]))
    for _ in range(rng.randint(0, 2)):
        lines.append(rng.choice(["    r = 0x10;", "    g = 5;", "    f(x);", "    k = 1;"]))
    if rng.random() < .85:
        lines.append(rng.choice(["    func_80001000(a, b);", "    x = bar(1);"]))
    base = rng.choice(["v", "vtx", "buf"])
    lit = rng.choice(["0xFF", "255", "0x80", "0", "0xFFu", "3U"])
    fields = rng.sample([("cn", 0), ("cn", 1), ("cn", 2), ("cn", 3), ("ob", 0), ("ob", 1), ("tc", 0), ("flag", None)], rng.randint(4, 8))
    nrec = rng.randint(2, 4)
    nrec = max(nrec, 3 if len(fields) < 5 else 2)
    run = []
    for r in range(nrec):
        for f, i in fields:
            val = lit if (f == "cn" or rng.random() < .15) else rng.choice(["-size", "0", "x + 1", "y", "-size", "0", "0x20", "q[1]", "-size", "0", "y", "x + 1"] + (["h(2)", "z++", base] if rng.random() < .15 else []))
            if rng.random() < .05:
                val = rng.choice(["010", "0x00", "7"])
            target = f"{base}[{r}].{f}" + (f"[{i}]" if i is not None else "")
            run.append(f"    {target} = {val};")
    if rng.random() < .1:
        rng.shuffle(run)
    if rng.random() < .1:
        run.insert(rng.randint(0, len(run)), rng.choice(["    foo();", "", "    /* c */", "    other[1].x = 2;"]))
    lines += run
    if rng.random() < .1:
        lines.append("    __asm__(\"nop\");")
    if rng.random() < .1:
        lines.append(common.c_text(rng, 2))
    src = func(rng, "\n".join(lines))
    return [src, "func_80001234" if rng.random() < .96 else "x"]


FUNCTIONS = {"constant_channel_locals.variants": variants}
