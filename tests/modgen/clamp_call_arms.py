"""Generators for clamp_call_arms: `v = value; if (v OP N) v = M; call(..., v, ...);`."""
from . import common

VALUES = ["obj[id].alpha", "a->b", "x", "f(1)", "a + b", "q++", "*p", "g.h", "v", "w = 1", "m & 0xFF"]
OPS = [">=", "<=", "==", "!=", ">", "<"]
NUMS = ["0xAA", "100", "-1", "0x64", "5U", "0"]
CALLS = ["set_alpha(gfxp, a)", "g(a)", "h(a, a)", "k(1, a, 2)", "set(a + 1)", "p(&a)", "f(a,\n a)", "foo(b)"]


def clamp(rng):
    v = rng.choice(["a", "a", "a", "b"])
    brace = rng.random() < .5
    value = rng.choice(VALUES)
    cond = f"if ({v} {rng.choice(OPS)} {rng.choice(NUMS)})"
    if brace:
        arm = f"{{\n        {v} = {rng.choice(NUMS)};\n    }}"
    else:
        arm = f"{v} = {rng.choice(NUMS)};"
    call = rng.choice(CALLS)
    out = f"    {v} = {value};\n    {cond} {arm}\n    {call};"
    if rng.random() < .15:
        out += f"\n    use({v});"
    if rng.random() < .1:
        out += f"\n    {v} = 0;"
    return out


def source(rng):
    out = ["void f(void) {"]
    for _ in range(rng.randint(1, 3)):
        out.append(clamp(rng))
        if rng.random() < .3:
            out.append("    " + common.c_text(rng, 3).replace("\n", " "))
    out.append("}")
    return "\n".join(out)


def variants(rng):
    return [source(rng), rng.choice(["f"] * 9 + ["z"])]


FUNCTIONS = {"clamp_call_arms.variants": variants}
