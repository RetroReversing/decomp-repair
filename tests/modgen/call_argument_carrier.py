"""Generators for call_argument_carrier: `v = (f(A) OP K) & M;` sites."""
from . import common


def site(rng, i):
    v = rng.choice(["temp_v0", "x", "temp_v1"])
    f = rng.choice(["func_800449BC", "g", "if", "ALIGN"])
    arg = rng.choice(["(D_8009427C + 0xF) & ~0xF", "D_8009427C", "a, b", "g() + 1", "x = 3", "i++", "(D + 0xF) & ~0xF", "", f"{v} + 1"])
    op = rng.choice("+-|^&")
    k = rng.choice(["0xF", "0x1F", "(a + 1)", "K"])
    m = rng.choice(["~0xF", "~0x1F", "0xFF"])
    end = rng.choice([";", ";", ";", ""])
    return f"    {v} = ({f}({arg}) {op} {k}) & {m}{end}"


def variants(rng):
    sites = [site(rng, i) for i in range(rng.choice([0, 1, 1, 1, 2, 3]))]
    other = rng.choice(["    D_800AD450 = temp_v0;", "    func_80044120(1);", "    carry = 1;", "    int carry2;"])
    body = []
    for s in sites:
        body.append(s)
        body.append(other)
    src = "s32 func_800449BC();\nvoid f(void) {\n    s32 temp_v0;\n" + "\n".join(body) + "\n}\n"
    if rng.random() < .05:
        src += common.c_text(rng, 4)
    if rng.random() < .03:
        src = src.replace("{\n", "{ ", 1).replace("\n}", " }")
    return [src, rng.choice(["f"] * 12 + ["h"])]


FUNCTIONS = {"call_argument_carrier.variants": variants}
