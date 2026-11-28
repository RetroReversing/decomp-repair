"""Generators for scalar_reload_volatile_repairs (tests/module_diff.py)."""
from . import common
from .wave3_m_common import func


def variants(rng):
    names = ["gAction", "D_80001000", "gMenu", "gFlag"]
    decls, body = [], []
    for g in rng.sample(names, rng.randint(1, 4)):
        ty = rng.choice(["u16", "s32", "volatile u8", "unsigned int", "const u32", "f32", "u8 *", "long int", "struct S"])
        decls.append(f"extern {ty} {g};" if rng.random() < .9 else f"{rng.choice(['', '  '])}extern {ty} {g} ;")
        if rng.random() < .1:
            decls.append(f"#define {g} (*(u8 *)0x80)")
        store = rng.choice([f"{g} = 1;", f"{g} += 2;", f"{g} <<= 1;", f"{g} == 1;", f"x = &{g};", f"*{g} = 3;", f"({g}) = 1;", f"{g}[0] = 1;"])
        read = rng.choice([f"func({g});", f"y = {g};", f"s.{g} = 1;", f"p->{g};", f"{g} = 4;"])
        body += rng.sample([store, read], 2) if rng.random() < .2 else [store, read]
    if rng.random() < .2:
        body.append(common.c_text(rng, 4))
    name = "func_80001234" if rng.random() < .95 else "missing"
    pre = "\n".join(decls) + "\n"
    return [func(rng, "    " + "\n    ".join(body), pre=pre), name]


FUNCTIONS = {"scalar_reload_volatile_repairs.variants": variants}
