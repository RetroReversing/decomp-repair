"""Generators for address_global_pointer (tests/module_diff.py): m2c `extern s32 D_...;` words used only as `D + offset` bases."""
from . import common

SYMS = ["D_80090000", "D_800A1234", "gBase", "D_80000010"]
KINDS = ["s32", "u32", "int", "M2C_UNK", "M2C_UNK32", "u8", "s16"]


def use(rng, sym):
    return rng.choice([f"x = {sym} + 8;", f"return {sym} + arg0;", f"y = ({sym} + 4) + 1;", f"f({sym} + 16, {sym} + 20);", f"z = {sym};",
                       f"z = {sym} + +1;", f"z = {sym} += 4;", f"z = a * {sym} + 1;", f"z = arg0 + {sym};", f"z = {sym}++ + 1;"] if rng.random() < .25 else
                      [f"x = {sym} + 8;", f"return {sym} + arg0;", f"f({sym} + 16, {sym} + 20);", f"z = ({sym} + 4);"])


def source(rng):
    syms = rng.sample(SYMS, rng.randint(1, 3))
    pre = "".join(rng.choice(["", "  ", "\t"]) + f"extern {rng.choice(KINDS[:5] if rng.random() < .93 else KINDS)} {s};\n" for s in syms)
    if rng.random() < .1:
        pre += f"extern s32 {syms[0]};\n"
    body = "\n    ".join(use(rng, rng.choice(syms)) for _ in range(rng.randint(1, 4)))
    return pre + "void f(s32 arg0) {\n    " + body + "\n    " + common.c_text(rng, 2) + "\n}\n"


def variants(rng):
    src = source(rng)
    header = rng.choice(["", "", "", "extern s32 D_80090000;", None, "/* gBase */ int q;"])
    return [src, rng.choice(["f"] * 9 + ["g"]), header]


FUNCTIONS = {"address_global_pointer.variants": variants}
