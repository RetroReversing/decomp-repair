"""Generators for halfword_store_copy (tests/module_diff.py)."""
from . import common
from .wave3_m_common import func


def variants(rng):
    w = rng.choice(["w", "val", "tmp"])
    ind = rng.choice(["    ", "\t", "  "])
    cast = lambda: rng.choice(["(u16)", "(s16)", "( u16 )", "(u16)", "(s32)"])
    stores = [f"{ind}    *{p} = {cast()} {w if rng.random() < .93 else 'other'};" for p in rng.sample(["p", "q", "r"], rng.randint(1, 3))]
    if rng.random() < .1:
        stores.append(f"{ind}    z = {w};")
    call = rng.choice([f"{ind}    f((s16) {w});", f"{ind}    g({w}, 1);", f"{ind}    x = 1;"])
    pre = rng.choice(["", "", f"{ind}n = 5;\n", f"{ind}n = {w};\n"])
    body = (f"{ind}{w} = {rng.choice(['G', 'g[1] + 2', '*ptr'])};{rng.choice(['', ' '])}\n{pre}{ind}if ({rng.choice(['c', 'a == b', 'x(y)'])}) {{\n{call}\n{ind}}}"
            f"{rng.choice([' ', chr(10) + ind])}else {{\n" + "\n".join(stores) + f"\n{ind}}}")
    if rng.random() < .08:
        body += f"\n{ind}copy = 1;"
    if rng.random() < .1:
        body += "\n" + common.c_text(rng, 4)
    name = "func_80001234" if rng.random() < .95 else "missing"
    return [func(rng, body), name, rng.choice(["", "u16 x;"])]


FUNCTIONS = {"halfword_store_copy.variants": variants}
