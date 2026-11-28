"""Generators for unit_term_product (tests/module_diff.py): float products plus one factor."""
from . import common

NAMES = ["a", "b", "s", "scale", "t", "x1"]


def term(rng, fl):
    a, b = rng.choice(fl), rng.choice(fl)
    if rng.random() < .15:
        a = rng.choice(NAMES)
    t = rng.choice([f"{a} * {b} + {b}", f"{b} * {a} + {b}", f"{a} * {b} + {a}", f"{a} * {b} + {b} * 2", f"{a}*{b} + {b}", f"{a} * {b} + {b}[0]",
                    f"{a} * {b} + {b}->x", f"{a} * {b} + {b}.y", f"{a} * {b} + {b}()", f"x.{a} * {b} + {b}", f"{a} * {b} + {b}x", f"{a} * {b} + {b} / 2"])
    pre = rng.choice(["", "", "x = ", "return ", "return", "f(", "y = (", "z = 2 * ", "a[", "p->", "q = u + ", ", "])
    return rng.choice(["    ", "", "\t", "  "]) + pre + t + rng.choice([";", ");", ";", ", 1);", ""])


def variants(rng):
    fl = rng.sample(NAMES, 3)
    decls = []
    for n in fl:
        if rng.random() < .85:
            decls.append(rng.choice([f"f32 {n};", f"float {n};", f"f32 {n}, zz;", f"float p, {n};", f"f32 {n} = 1.0f;", f"f32 *{n};", f"s32 {n};"]))
    params = rng.choice(["", f"f32 {fl[0]}, f32 {fl[1]}", f"float {fl[0]}, s32 q"])
    body = [term(rng, fl) for _ in range(rng.randint(0, 5))]
    if rng.random() < .2:
        body.append("    " + common.c_text(rng, 4).replace("\n", " "))
    text = "\n".join(decls[:1]) + f"\nf32 func_80001000({params or 'void'}) {{\n" + "\n".join("    " + d for d in decls[1:]) + "\n" + "\n".join(body) + "\n}\n"
    if rng.random() < .1:
        text += "void func_80003000(void) {\n" + term(rng, fl) + ";\n}\n"
    return [text, rng.choice(["func_80001000"] * 9 + ["func_80003000"])]


FUNCTIONS = {"unit_term_product.variants": variants}
