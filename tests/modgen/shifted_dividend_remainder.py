"""Generators for shifted_dividend_remainder (tests/module_diff.py): `(x >> k) - ((x / (n << k)) * n)` shapes."""

DRAFT = '''void func_tick(void *arg0) {
    s32 temp_a1;
    s32 temp_v0;

    temp_v0 = (*(s32 *)((s8 *)(arg0) + 0x38));
    temp_a1 = temp_v0 + 1;
    (*(s8 *)((s8 *)(arg0) + 0x77)) = (s8) (((s32) (*(s32 *)((s8 *)(arg0) + 0x34)) >> 1) - (((*(s32 *)((s8 *)(arg0) + 0x34)) / 10) * 5));
    (*(u16 *)((s8 *)(arg0) + 0x6A)) = (u16) ((*(u16 *)((s8 *)(arg0) + 0x42)) + ((temp_a1 >> 1) - (((temp_v0 + 1) / 14) * 7)));
}
'''


def expr(rng):
    k = rng.choice([1, 2, 3, 1, 2, 16, 0])
    n = rng.choice([3, 5, 7, 6, 12, 4, 8, 1, 0x5, "0xC", "010", "5u", "5U"])
    nv = int(str(n).rstrip("uU"), 0) if str(n) not in ("010",) else 8
    m = rng.choice([nv << k, nv << k, nv << k, (nv << k) + 1, nv])
    x = rng.choice(["x", "x", "y", "(s32) x", "(x)", "M2C_FIELD(p, s32 *, 0x34)", "(u8) M2C_FIELD(p, u8 *, 0x79)", "M2C_FIELD(p, u8 *, 0x79)", "x + 1"])
    y = rng.choice([x, x, x, "y", "(s32) " + x, "(" + x + ")"])
    shifted = f"({x} >> {k})" if rng.random() < .8 else f"{x} >> {k}"
    quot = rng.choice([f"({y} / {m})", f"({y} / {m})", f"(({y} / {m}) >> 0)", f"({y} / {m})", "q", f"({y} / {m}) >> 1"])
    prod = rng.choice([f"({quot} * {n})", f"({n} * {quot})", f"{quot} * {n}", f"(p2 * {n})"])
    if rng.random() < .3:
        shifted = rng.choice(["half", shifted])
    return f"{shifted} - {prod}"


def args(rng):
    kind = rng.random()
    lines = ["void func_tick(s32 x, s32 y, s32 *out, void *p) {", "    s32 q;", "    s32 p2;", "    s32 half;", "    u32 u;", ""]
    if rng.random() < .5:
        lines += [f"    half = x >> {rng.choice([1, 2, 3])};", f"    q = x / {rng.choice([12, 10, 6, 24])};", f"    p2 = q * {rng.choice([3, 5, 6])};"]
    if rng.random() < .15:
        lines += ["    q = 1;"]
    for _ in range(rng.randint(1, 3)):
        e = expr(rng)
        lines.append(rng.choice([f"    *out = {e};", f"    *out = (s8) ({e});", f"    return {e};", f"    foo({e});", f"    *out = base + ({e});", f"    *out = {e} + 1;", f"    *out = u32 + ({e});"]))
    if kind < .15:
        lines = [l.replace("s32", "u32") for l in lines]
    lines.append("}")
    src = "\n".join(lines) + "\n"
    if rng.random() < .15:
        src = DRAFT
        if rng.random() < .5:
            src = src.replace("/ 10) * 5", rng.choice(["/ 10) * 5", "/ 12) * 5", "/ 8) * 4", "/ 10) * 6"]))
        return [src, "func_tick"]
    return [src, rng.choice(["func_tick"] * 30 + ["none"])]


FUNCTIONS = {"shifted_dividend_remainder.variants": args}
