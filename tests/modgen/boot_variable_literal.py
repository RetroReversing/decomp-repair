"""Generators for boot_variable_literal (tests/module_diff.py): reads of `osMemSize` and the `D_8000031x` names."""
from . import common

SYMS = ["osTvType", "osRomType", "osRomBase", "osResetType", "osCicId", "osVersion", "osMemSize",
        "D_80000300", "D_80000304", "D_80000308", "D_8000030C", "D_80000310", "D_80000314", "D_80000318"]
TYPES = ["u32", "s32", "unsigned int", "unsigned   int", "u16", "int", "volatile u32", "long", "s8"]


def use(rng, sym):
    return rng.choice([
        f"    x = {sym};", f"    y = {sym} + 1;", f"    {sym} = 3;", f"    p = &{sym};", f"    {sym}++;", f"    {sym} += 2;",
        f"    z = *(u16 *)&{sym};", f"    z = *( volatile s8 * ) & {sym};", f"    k = {sym}[0];", f"    k = a.{sym};",
        f"    k = a->{sym};", f"    if ({sym} == 0) {{ q(); }}", f"    x = {sym} & &{sym};", f"    --{sym};", f"    w = f({sym}, {sym});"])


def variants(rng):
    syms = rng.sample(SYMS, rng.randint(1, 3))
    decls = ""
    for s in syms:
        if rng.random() < .6:
            decls += f"extern {rng.choice(TYPES)} {s};\n"
    body = "\n".join(use(rng, s) for s in syms for _ in range(rng.randint(1, 2)))
    if rng.random() < .2:
        body += "\n" + common.c_text(rng, 4)
    src = decls + "void f(void) {\n" + body + "\n}\n"
    header = ""
    if rng.random() < .4:
        header = "".join(f"extern {rng.choice(TYPES)} {s};\n" for s in syms if rng.random() < .7)
        if rng.random() < .2:
            header += "/* extern u32 osMemSize; */\n"
    if rng.random() < .05:
        src = src.replace("{\n", "{\n#if 1\n", 1)
    return [src, rng.choice(["f"] * 9 + ["zz"]), header]


FUNCTIONS = {"boot_variable_literal.variants": variants}
