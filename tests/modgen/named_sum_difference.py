"""Generators for named_sum_difference (tests/module_diff.py): `(local + K)` operands of a `+`/`-` with another value."""


def variants(rng):
    ty = rng.choice(["s32", "u32", "int", "unsigned int", "u16", "unsigned  int", "s16"])
    decls = [f"    {ty} angle;", f"    {rng.choice(['s32', 'u32'])} k, other;"] if rng.random() < .9 else []
    if rng.random() < .1:
        decls.append("    f32 angle;")
    lines = []
    for _ in range(rng.randint(1, 4)):
        loc = rng.choice(["angle", "k", "other", "arg0"])
        sign = rng.choice("+-")
        const = rng.choice(["0x200", "4", "16u", "0XFFl", "7"])
        e = f"({loc} {sign} {const})"
        shape = rng.choice([f"{e} - (spread() >> 5)", f"x + {e}", f"{e} + y", f"y - {e}", f"{e} - 3", f"4 + {e}", f"f{e}", f"{e}", f"x ++{e}",
                            f"z[1] - {e}", f"-{e}", f"a * {e}", f"({e}) - b", f"x - -{e}", f"if {e} + 1"])
        lines.append(rng.choice([f"    x = {shape};", f"    r = g({shape});", f"    x = {shape}; /* {e} - 2 */"]))
    if rng.random() < .1:
        lines.append("    named_sum = 1;")
    if rng.random() < .1:
        lines.append("    asm(\"nop\");")
    src = f"void f(s32 arg0, {rng.choice(['s32', 'u32'])} angle2)\n{{\n" + "\n".join(decls + lines) + "\n}\n"
    return [src, "f" if rng.random() < .95 else "g"]


FUNCTIONS = {"named_sum_difference.variants": variants}
