"""Generators for load_sum_split (tests/module_diff.py): `p = base->f + off;` statements and the two-statement spelling."""
from . import common

VARS = ["p", "q", "temp_v0", "idx", "v"]
LOADS = ["*(s32 *)(base + 0x3C)", "s->field", "a->b->c", "*ptr", "*(u8 *)(x + 4)", "g()->x", "i++ + 1", "s->p"]
RIGHTS = ["off", "4", "0x10", "n", "p", "1.5", "a+b"]


def statement(rng):
    v, f = rng.sample(VARS, 2)
    load = rng.choice(LOADS)
    right = rng.choice(RIGHTS)
    if rng.random() < .1:
        load = load + " + " + v
    pad = rng.choice(["    ", "    ", "\t", ""])
    if rng.random() < .45:
        return f"{pad}{v} = {load} + {right};"
    return f"{pad}{f} = {load};" + rng.choice(["\n", " ", "\n\n"]) + f"{pad}{v} = {rng.choice([f, f, v])} + {rng.choice(['off', '8', '0x20', 'x y'])};"


def decls(rng):
    out = []
    for v in VARS:
        if rng.random() < .8:
            out.append("    " + rng.choice(["s32 ", "register int ", "unsigned int ", "u8 *", "s32 * "]) + v + ";")
    return out


def variants(rng):
    body = decls(rng) + [statement(rng) for _ in range(rng.randint(0, 4))]
    if rng.random() < .3:
        body.insert(rng.randint(0, len(body)), rng.choice(["    use(p);", "    p = 3;", "    q + p;", "#define X 1", common.c_text(rng, 4)]))
    rng.shuffle(body) if rng.random() < .3 else None
    arch = rng.choice(["mips"] * 9 + ["arm"])
    return ["void func_80001000(void) {\n" + "\n".join(body) + "\n}\nvoid other(void) {\n" + statement(rng) + "\n}\n",
            rng.choice(["func_80001000"] * 9 + ["missing"]), arch]


FUNCTIONS = {"load_sum_split.variants": variants}
