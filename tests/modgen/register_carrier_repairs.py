"""Generators for register_carrier_repairs: m2c drafts with a `var_aN` copy of a parameter, set in commas, copied, and passed as a
trailing call argument whose prototype is above the function; each piece varies or is spoiled now and then."""
from . import common

CALLEES = ["f", "g", "func_80001"]


def call(rng, v, reg):
    f = rng.choice(CALLEES[:2] if rng.random() < .8 else CALLEES)
    a = rng.choice(["arg1 * k", "x", "a + b", "h(y, z)", "", "arg1"])
    forms = [f"{f}({a}, {v})" if a else f"{f}({v})", f"{f}({a}, {v})" if a else f"{f}({v})", f"{f}({v}, {a or 1})", f"{f}({a}, 0, {v})", f"{f}({a})"]
    return rng.choice(forms[:2] if rng.random() < .7 else forms)


def source(rng):
    reg = rng.choice([0, 0, 0, 1, 2])
    v = f"var_a{reg}"
    arg = rng.choice(["arg0", "arg0", "arg1", "other"])
    protos = []
    for f in CALLEES:
        if rng.random() < .8:
            protos.append(rng.choice([f"f32 {f}(f32, void *);", f"f32 {f}(f32, void *, s32);", f"void {f}(void *);", f"extern f32 {f}(f32 a, void *b);", f"s32 {f}(void);"]))
    sig = rng.choice(["void func(void *arg0, f32 arg1) {", "void func(void *arg0, f32 arg1)\n{", "void func(s32 arg0, s32 arg1) {"])
    decl = rng.choice([f"    void *{v};", f"    s32 {v};", f"    u32 {v};", ""]) if rng.random() < .9 else ""
    lines = [decl, f"{rng.choice(['    ', '\t', ''])}{v} = {arg};" if rng.random() < .95 else "", f"    temp_s0 = {v};" if rng.random() < .8 else "",
             f"    if ((D == 0) || ({v} = (void *)1, (E == 1))) {{" if rng.random() < .6 else "    if (D) {",
             f"        x = 1.0f / {call(rng, v, reg)};", "    }",
             f"    {call(rng, v, reg)};" if rng.random() < .5 else "",
             f"    y = {v} + 1;" if rng.random() < .08 else "",
             f"    z = {v};" if rng.random() < .1 else "",
             f"    {common.c_text(rng, 3)}" if rng.random() < .05 else ""]
    return "\n".join(protos) + "\n" + sig + "\n" + "\n".join(l for l in lines if l) + "\n}\n"


def args(rng):
    return [source(rng), rng.choice(["func", "func", "func", "other"])]


FUNCTIONS = {"register_carrier_repairs.variants": args}
