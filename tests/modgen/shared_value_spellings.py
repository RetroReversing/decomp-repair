"""Generators for shared_value_spellings (tests/module_diff.py): m2c bodies with `V = E * K;` product locals and
`v = *(T *)((char *)p + o); ... *(T *)((char *)p + o) = (T)(v + d);` field read-modify-write pairs."""
import random
from .wave3_m_common import func

TYPES = ["s32", "u8", "s16", "u32", "u16", "s8"]
NUMS = ["8", "0xE8", "0x18", "4u", "12", "0x10L", "3"]


def product_part(rng, idx):
    out = ""
    names = rng.sample(["temp_a3", "temp_a1", "prod", "off"], rng.randint(1, 3))
    for n in names:
        if rng.random() < .93:
            out += f"    {rng.choice(['s32', 'int', 'u8', 'unsigned int', 'f32'])} {n};\n"
    for n in names:
        e = idx if rng.random() < .9 else n
        out += f"    {n} = {e} {rng.choice(['*', '* ', '*'])} {rng.choice(NUMS)};\n"
        if rng.random() < .15:
            out += f"    {idx} = {idx} + 1;\n"
        if rng.random() < .1:
            out += f"    {n} = {n} + 1;\n"
    for n in names:
        for _ in range(rng.randint(0, 3)):
            out += "    " + rng.choice([f"x = base + {n};", f"foo({n}, {n});", f"y = {n} + {idx};", f"p[{n}] = 1;", f"q = &{n};" if rng.random() < .1 else f"z = {n};"]) + "\n"
    return out


def field(p, o, t):
    return f"*(({t} *)(((char *){p}) + {o}))"


def field_part(rng):
    t = rng.choice(TYPES)
    p = rng.choice(["arg0", "obj", "p"])
    o = rng.choice(["0x14", "8", "0x20", "4"])
    v = rng.choice(["temp_v0", "v", "val"])
    d = rng.choice(["1", "arg1", "0x10", "temp_a0", v, p])
    t2 = t if rng.random() < .93 else rng.choice(TYPES)
    out = f"    {rng.choice(['s32', 'int', 'u8'])} {v};\n" if rng.random() < .5 else ""
    out += f"    {v} = {field(p, o, t)};\n"
    mid = rng.choice(["", "    foo();\n", f"    {v} = 3;\n", f"    {p} = other;\n", f"    {field(p, o, t)} = 2;\n", "    bar(v);\n"])
    out += mid
    out += f"    {field(p, o if rng.random() < .93 else '0x18', t)} = ({t2})({v} + {d});\n"
    return out


def variants(rng):
    body = ""
    idx = rng.choice(["idx", "i", "arg1"])
    if rng.random() < .7:
        body += product_part(rng, idx)
    if rng.random() < .5:
        body += field_part(rng)
        if rng.random() < .3:
            body += field_part(rng)
    body += rng.choice(["", "    return 0;\n"])
    name = "func_80001234" if rng.random() < .96 else "nothere"
    return [func(rng, body, name="func_80001234"), name]


FUNCTIONS = {"shared_value_spellings.variants": variants}
