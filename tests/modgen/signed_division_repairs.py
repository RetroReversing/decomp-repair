"""Generators for signed_division_repairs (tests/module_diff.py): m2c's signed power-of-two division shapes (shift with a
correction), the addend form and the sign-bit form, with wrong constants and uses of the temporaries as spoilers."""
import random


def num(rng, v):
    return rng.choice([hex(v), str(v), hex(v).upper().replace("0X", "0x")])


def shape(rng):
    n = rng.choice([8, 8, 0x10, 4, 1])
    c = (1 << n) - 1 if rng.random() < .9 else (1 << n)
    q, t = rng.choice([("q", "t"), ("q", "t"), ("a", "b")])
    cast = rng.choice(["(s32) ", "", ""])
    lines = [f"    {q} = {t} >> {num(rng, n)};", f"    if ({t} < 0) {{", f"        {q} = {cast}({t} + {num(rng, c)}) >> {num(rng, n)};", "    }"]
    use = rng.choice([f"    r = ({t} - ({q} << {num(rng, n)})) + {q};", f"    r = {q} * 3;", f"    r = ({t} - ({q} << 0x10));", f"    foo({q});"])
    extra = rng.choice(["", "", f"    {q} = {t} * 2 + {q};", f"    {q} = {q} + 1;\n    r = {q};", f"    if ({q} == 1) {{ r = 0; }}"])
    return "\n".join(lines + [use] + ([extra] if extra else []))


def addend(rng):
    n = rng.choice([8, 4, 0x10])
    a = rng.choice([0, 0, 0x10, 5])
    b = a + (1 << n) - 1 if rng.random() < .9 else 3
    plus = f" + {num(rng, a)}" if a else ""
    between = rng.choice(["", "", "    z = 1;\n", "    z = v;\n", "    f(x);\n"])
    use = rng.choice(["", "", "    r = v;\n"])
    return (f"    v = x{plus};\n{between}    if (v < 0) {{\n        v = x + {num(rng, b)};\n    }}\n"
            f"    t = v >> {num(rng, n)};\n{use}    r = t;")


def sign_fix(rng):
    n = rng.choice([8, 4])
    c = (1 << n) - 1 if rng.random() < .9 else 7
    cond = rng.choice(["t & 0x800000", "w < 0", "t > 5", "(t & 0x8000)"])
    line = rng.choice([f"    r = w >> {num(rng, n)};", f"    r = (w >> {num(rng, n)}) + (w >> {num(rng, n)});", "    r = w >> 3;", f"    r = x.w >> {num(rng, n)};"])
    return f"    if ({cond}) {{\n        w += {num(rng, c)};\n    }}\n{line}"


def args(rng):
    parts = []
    for _ in range(rng.randint(1, 3)):
        parts.append(rng.choice([shape, shape, addend, sign_fix])(rng))
    decl = rng.choice(["    s32 q;\n", "    int q;\n", "", "    s32 q, w;\n"])
    src = f"int func_80001(int t) {{\n{decl}" + "\n".join(parts) + "\n    return r;\n}\n"
    if rng.random() < .03:
        src = src.replace("0x10", "010", 1)
    return [src, rng.choice(["func_80001"] * 9 + ["other"])]


FUNCTIONS = {"signed_division_repairs.variants": args}
