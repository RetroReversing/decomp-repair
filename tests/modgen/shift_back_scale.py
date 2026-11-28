"""Generators for shift_back_scale (tests/module_diff.py)."""
from . import common
from .wave3_m_common import func


def expr(rng):
    e = rng.choice(["entry", "entry + 0xF", "(entry + 0xF)", "(u32) (entry + 0xF)", "(u32)entry", "a.b + 15", "tab[i] + 3", "p->n", "x", "(x + y)", "f(a)"])
    n = rng.choice([2, 3, 4, 5, 8, 4])
    m = rng.choice([1 << n, 1 << n, (1 << n) * 2, 3, 0, 1 << n])
    ms = rng.choice([str(m), hex(m), hex(m).upper().replace("0X", "0x"), "0" + str(m) if rng.random() < .01 else str(m)])
    ns = rng.choice([str(n), hex(n)])
    form = rng.randint(0, 7)
    if form == 0:
        return f"(({e}) >> {ns}) * {ms}"
    if form == 1:
        return f"(({e} >> {ns})) * {ms}"
    if form == 2:
        return f"{e} / {ms} * {ms}"
    if form == 3:
        return f"(({e}) >> {ns}) << {ns}"
    if form == 4:
        return f"(({e} + 0xF) >> {ns}) << {rng.choice([ns, '5'])}"
    if form == 5:
        return f"ALIGN16({rng.choice(['size', 'size + 1', '(size)'])})"
    if form == 6:
        return f"(u32) ({e}) / {ms} * {ms}"
    return f"((u32)({e}) >> {ns}) * {ms}"


def variants(rng):
    lines = []
    decls = rng.sample(["u32 entry;", "u32 a;", "s32 x;", "u32 x;", "u32 y;", "u32 size;", "u32 i;", "s32 p;"], rng.randint(0, 5))
    header = []
    if rng.random() < .5:
        header.append(rng.choice(["#define ALIGN16(x) (((x) + 0xF) >> 4) << 4", "#define ALIGN16(v) ((v + 0xF) >> 4) << 4", "#define ALIGN16(x) ((((x) + 0xF) >> 4) << 4)", "#define BAD(x) x"]))
    for _ in range(rng.randint(1, 4)):
        lhs = rng.choice(["size", "x", "p->s", "y", "arr[1]"])
        lines.append(rng.choice([f"{lhs} = {expr(rng)};", f"    {lhs} = {expr(rng)};", f"if (a) {lhs} = {expr(rng)};", f"foo(); {lhs} = {expr(rng)};", f"{lhs} = {expr(rng)} /* c */;"]))
    if rng.random() < .1:
        lines.append(common.c_text(rng, 2))
    src = func(rng, "    " + "\n    ".join(decls + lines))
    hdr = "\n".join(header)
    return [src, "func_80001234" if rng.random() < .96 else "x", hdr]


FUNCTIONS = {"shift_back_scale.variants": variants}
