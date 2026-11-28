"""Generators for parameter_mask_drop_repairs.variants: masked word parameters and the target's `andi` count."""
from . import common

PARAMS = ["arg0", "arg1", "a", "x"]
TYPES = ["s32", "u32", "int", "unsigned int", "unsigned", "s16", "u8", "float"]
MASKS = ["0xFFFF", "0xFF", "0xffff", "0xff", "0xFFF", "0xFFFFF"]


def source(rng):
    ps = rng.sample(PARAMS, rng.randint(1, 3))
    types = [rng.choice(TYPES[:5] * 3 + TYPES[5:]) for _ in ps]
    sig = ", ".join(f"{t} {p}" for t, p in zip(types, ps)) if rng.random() < .97 else "void"
    body = []
    for _ in range(rng.randint(1, 6)):
        p = rng.choice(ps)
        mask = rng.choice(MASKS[:4] * 3 + MASKS[4:])
        sp = rng.choice(["", " "])
        k = rng.random()
        if k < .75:
            body.append(f"    foo(({sp}{p}{sp}&{sp}{mask}{sp}));")
        elif k < .85:
            body.append(f"    x = {p} & {mask};")
        else:
            body.append("    " + common.c_text(rng, 4))
    head = rng.choice(["void", "int", "extern void"])
    return f"{head} f({sig}) {{\n" + "\n".join(body) + "\n}\n"


def asm(rng):
    if rng.random() < .08:
        return ""
    rows = []
    for _ in range(rng.randint(0, 5)):
        rows.append(f"andi ${rng.choice(['v0', 'a0', 't0'])}, ${rng.choice(['a0', 'v0'])}, {rng.choice(MASKS[:4] * 3 + MASKS[4:])}")
        if rng.random() < .3:
            rows.append(common.c_text(rng, 3))
    return "\n".join(rows) + "\nnop"


def variants(rng):
    return [source(rng), "f" if rng.random() < .95 else "g", asm(rng)]


FUNCTIONS = {"parameter_mask_drop_repairs.variants": variants}
