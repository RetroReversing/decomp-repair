"""Generators for folded_shift_quotient (tests/module_diff.py): `x / 192` that the target writes `(x >> 3) / 24`."""


def args(rng):
    lines = ["void func_tick(s32 x, s32 y, s32 *out) {", "    s32 t;", ""]
    for _ in range(rng.randint(1, 3)):
        n = rng.choice([192, 24, 12, 48, 96, 40, 6, 7, 8, 5, 0x60, "0xC0", "010", "192u", "1536", 3 << 20, 100])
        x = rng.choice(["x", "x", "y", "(x + 1)", "nextValue()", "obj->f", "foo(a, b)", "x + 1", "(s32) x", "x * 2", "x >> 1", "-x"])
        e = rng.choice([f"{x} / {n}", f"({x}) / {n}", f"({x} / {n})", f"{x} / ({n})", f"{x} / {n} - 1", f"{x} / {n} * 2", f"{x} / {n} + 3", f"{x} / y"])
        lines.append(rng.choice([f"    *out = {e};", f"    return {e};", f"    t = {e};", f"    foo({e});", f"    *out = (s8) ({e});"]))
    lines.append("}")
    src = "\n".join(lines) + "\n"
    if rng.random() < .5:
        asm = ""
    else:
        asm = "\n".join(rng.choice([f"sra $v0, $a0, {rng.choice([1, 2, 3, 4, 5, 6, 31, '0x3', '08'])}", f"srl $t0,$t1,{rng.choice([1, 3, 5])}", "addu $v0, $v0, $a0"])
                        for _ in range(rng.randint(1, 4)))
    return [src, rng.choice(["func_tick"] * 30 + ["none"]), asm]


FUNCTIONS = {"folded_shift_quotient.variants": args}
