"""Generators for shared_constant_store_repairs (tests/module_diff.py): cross-jumped constant stores."""
from .wave3_m_common import func


def jump(rng, v, label, ind):
    k = rng.choice(["2", "0x10", "-3", "7u", "4"])
    return rng.choice([f"{ind}{v} = {k};\n{ind}goto {label};\n", f"{ind}{v} = {k};\n{ind}goto {label};\n", f"{ind}{v}={k} ;  \n\t{ind}goto  {label} ;\n"])


def variants(rng):
    v = rng.choice(["v", "temp", "x"])
    label = rng.choice(["block_30", "lbl"])
    ind = rng.choice(["    ", "\t"])
    k = rng.choice(["1", "0", "-1", "0x20", "5L"])
    stmt = rng.choice([f"M2C_FIELD(arg0, s16 *, 0x7A) = {v};", f"*p = {v};", f"set({v});", f"y = {v} + {v};", f"{v} = 3;", f"q = z->{v};", f"f({v}) ;",
                       f"if ({v}) go();", f"{v} == 2;"])
    closers = rng.choice(["", f"{ind}}}\n", f"{ind}}}\n{ind}}}\n"])
    ret = rng.choice([f"{ind}return;", f"{ind}  return ;"])
    label_block = f"{ind}{v} = {k};\n{label}:\n{ind}{stmt}\n{closers}{ret}\n"
    before = "".join(jump(rng, v, label, ind) for _ in range(rng.choice([0, 0, 1])))
    after = "".join(jump(rng, v, label, ind) for _ in range(rng.choice([0, 1, 1, 2])))
    if rng.random() < .1:
        after += rng.choice([f"{ind}goto {label};\n", f"{ind}{v} = 4;\n"])
    decl = rng.choice([f"{ind}s32 {v};\n", f"{ind}s32 {v};\n", f"{ind}unsigned int * {v} ;\n", ""])
    body = decl + before + label_block + after
    return [func(rng, body.rstrip("\n")), "func_80001234" if rng.random() < .95 else "none"]


FUNCTIONS = {"shared_constant_store_repairs.variants": variants}
