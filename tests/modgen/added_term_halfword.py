"""Generators for added_term_halfword (tests/module_diff.py): `A + ((x << k) - C)` and its re-associated spellings on byte
operands (declared, cast, masked), with too-wide constants, unparenthesised shifts and non-byte names as spoilers."""
import random


def term(rng):
    x = rng.choice(["i", "i", "j", "n"])
    kind = rng.randrange(5)
    atom = {0: x, 1: x, 2: f"(u8) {x}", 3: f"({x} & 0xFF)", 4: f"((s8) {x})"}[kind]
    op = rng.choice(["<<"] * 3 + ["*"])
    k = rng.choice(["6", "6", "3", "0x4", "20", "16", "07", "010", "6U", "2L"]) if op == "<<" else rng.choice(["64", "0x40", "300", "2", "1000", "9"])
    c = rng.choice(["0x40", "64", "0x40", "1", "0x7000", "070", "100U"])
    sign = rng.choice(["-", "-", "+"])
    base = rng.choice(["pos.x", "a", "(s32) pos.x", "p->x", "(a)", "f(a)", "a[1]", "*q", "a + b"])
    shape = rng.randrange(6)
    t = f"({atom} {op} {k})"
    if shape == 0:
        return f"{base} + ({t} {sign} {c})"
    if shape == 1:
        return f"{base} + {t} {sign} {c}"
    if shape == 2:
        return f"({base} + {t}) {sign} {c}"
    if shape == 3:
        return f"{base} + {atom} {op} {k} {sign} {c}"
    if shape == 4:
        return f"{base} - ({t} {sign} {c})"
    return f"({base} + ({t} {sign} {c}))"


def args(rng):
    decl = rng.choice(["u8 i, j;", "s8 i;", "u8 i;", "s32 i;", "unsigned char i;", "signed char i, j;", "u8 n;", "int i; u8 j;"])
    lines = [f"    r = {term(rng)};" for _ in range(rng.randint(1, 3))]
    src = f"s32 func_80001(s32 a, {rng.choice(['u8 i', 's8 j', 'int n', 'u8 i'])}) {{\n    {decl}\n    s32 r;\n" + "\n".join(lines) + "\n    return r;\n}\n"
    if rng.random() < .1:
        src = src.replace("s32 func_80001(", "s32 func_80001 (", 1)
    if rng.random() < .05:
        src = src.replace("s32 r;", "s32 r; /* c */ #if 1", 1)
    return [src, rng.choice(["func_80001"] * 9 + ["other"])]


FUNCTIONS = {"added_term_halfword.variants": args}
