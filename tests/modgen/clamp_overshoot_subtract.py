"""Generators for clamp_overshoot_subtract (tests/module_diff.py): `if (y + h > bottom) { h = bottom - y; }` clamps."""
from . import common

NAMES = ["y", "h", "bottom", "top", "a->x", "s->w", "p.q", "limit", "w"]


def clamp(rng):
    h, bottom, y = rng.sample(NAMES, 3)
    if rng.random() < .05:
        bottom = h
    tot = rng.choice([f"{y} + {h}", f"{h} + {y}", f"{y} + {h}", f"{y}+{h}"])
    t = rng.choice([f"{tot} > {bottom}", f"{tot} >= {bottom}", f"{bottom} < {tot}", f"{bottom} <= {tot}", f"{tot} > {bottom}",
                    f"{tot} < {bottom}", f"(s16) {tot} > {bottom}", f"({tot}) > {bottom}", f"(u8){tot}  >  {bottom}", f"{y} - {h} > {bottom}"])
    if rng.random() < .8:
        m_, p_ = bottom, y
    else:
        m_, p_ = rng.choice(NAMES), rng.choice(NAMES)
    brace = rng.choice([" {", " {", "\n    {", " ", ""])
    return f"    if ({t}){brace}\n        {h} = {m_} - {p_};\n    }}"


def variants(rng):
    parts = [clamp(rng) for _ in range(rng.randint(0, 4))]
    if rng.random() < .3:
        parts.append(common.c_text(rng, 4))
    return ["void func_80001000(void) {\n" + "\n".join(parts) + "\n}\nvoid other(void) {\n" + clamp(rng) + "\n}\n",
            rng.choice(["func_80001000"] * 9 + ["missing"])]


FUNCTIONS = {"clamp_overshoot_subtract.variants": variants}
