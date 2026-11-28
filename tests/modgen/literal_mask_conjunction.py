"""Generators for literal_mask_conjunction (tests/module_diff.py): `x & (A & B)` inside a `|` chain, a return or an assignment."""
from . import common

LITS = ["0xFF0000", "0xFFFF", "0xFFFFu", "0xFF00", "0xFF", "0xF0F0", "0x0F0F", "255", "65535", "0xFFFFFFFF", "0xFF0000U", "0", "1", "0xff00UL", "0x7"]


def term(rng, x):
    r = rng.random()
    if r < .35:
        return f"({x} & {rng.choice(LITS)})"
    if r < .5:
        return f"({x} >> 0x18 << 0x18)"
    if r < .6:
        return f"hi({x})"
    return f"({x} & ({rng.choice(LITS)} & {rng.choice(LITS)}))"


def source(rng):
    ind = "  "
    out = ["u32 f(u32 x, u32 y) {", ind + "u32 v;"]
    for _ in range(rng.randint(1, 3)):
        x = rng.choice(["x", "y", "p->w"])
        a, b = rng.choice(LITS), rng.choice(LITS)
        if rng.random() < .005:
            a = "0" + str(rng.randint(1, 7))
        pair = f"{x} & ({a} & {b})" if rng.random() < .85 else f"{x} & ( {a}&{b} )"
        shape = rng.random()
        others = [term(rng, x) for _ in range(rng.randint(0, 3))]
        terms = others + [pair] if rng.random() < .5 else [pair] + others
        rng.shuffle(terms) if rng.random() < .4 else None
        if shape < .3:
            out.append(f"{ind}v = {' | '.join(terms)};")
        elif shape < .5:
            out.append(f"{ind}return {' | '.join(terms)};")
        elif shape < .7:
            out.append(f"{ind}v = ({' | '.join(terms)});")
        elif shape < .85:
            out.append(f"{ind}v = (({' | '.join(terms[:2])}) | {' | '.join(terms[2:]) or 'z'});")
        else:
            out.append(f"{ind}if ({pair}) {{ v = 1; }}")
        if rng.random() < .15:
            out.append(ind + common.c_text(rng, 4))
    out.append("}")
    return "\n".join(out)


def variants(rng):
    return [source(rng), rng.choice(["f"] * 19 + ["g"])]


FUNCTIONS = {"literal_mask_conjunction.variants": variants}
