"""Generators for scaled_byte_table: `extern char T[];` with m2c's `*((i * 2) + T)` uses, plus near misses."""
import random

NAME = "func_80001234"


def _use(rng, t, size):
    idx = rng.choice(["i", "idx + 1", "(a + b)", "arr[3]", "p->n", "f(x)", "(s32) k", "q.m", "x[i]"])
    prod = rng.choice([f"({idx} * {size})", f"(({idx}) * {size})", f"({idx}*{size})", f"({idx} * {size})", f"({idx} * {size})",
                       f"({idx} * {size})", f"({idx} * {size})", f"({idx} * {rng.choice([1, 3, 8])})", f"({idx})"][: rng.choice([6, 9, 9, 9, 9])])
    inner = rng.choice([f"{prod} + {t}", f"{t} + {prod}", f"{prod}+{t}", f"{t}+{prod}", f"{prod} + {t}", f"{prod} + {t}", f"{t} + {prod}"] + [f"{t} +"] * (rng.random() < .05))
    return rng.choice([f"*({inner})", f"*({inner})", f"* ({inner})", f"x + *({inner})"])


def variants(rng):
    t = rng.choice(["D_80001000", "tbl", "D_2"])
    decl = rng.choice(["extern char", "extern u8", "extern s8", "extern unsigned char", "extern signed char", "extern s32",
                       "extern char"]) + f" {t}{rng.choice(['[]', '[ ]', '[4]'])};"
    size = rng.choice([2, 4])
    lines = []
    for _ in range(rng.randint(1, 4)):
        use = _use(rng, t if rng.random() < .98 else "other", size if rng.random() < .95 else 6 - size)
        k = rng.random()
        if k < .5:
            lines.append(f"    {use} = 0;")
        elif k < .88:
            lines.append(f"    v = {use};")
        elif k < .93:
            lines.append(f"    // {t} note\n    g({t});")
        else:
            lines.append(f"    s = \"{t}\" + {use};")
    src = f"{decl}\nvoid {NAME}(void) {{\n" + "\n".join(lines) + "\n}\n"
    if rng.random() < .15:
        src += f"{decl.replace(t, 'D_3')}\n"
    header = rng.choice(["", "", "", f"extern int {t};", "int zz;"])
    return [src, NAME, header]


FUNCTIONS = {"scaled_byte_table.variants": variants}
