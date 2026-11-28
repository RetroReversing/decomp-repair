"""Generators for void_pointer_arithmetic (tests/module_diff.py): m2c-style functions with void * names."""
from . import common

NAMES = ["arg0", "arg1", "var_v1", "temp_a0", "D_80001000", "p", "buf_2"]
USES = ["{n} + 4", "{n} += 8", "{n}++", "{n}[2]", "*{n}", "x = 4 + {n};", "{n}->field", "{n}.f", "func_80002000({n})", "{n} == NULL", "return {n};",
        "y = {n} - 1;", "*(s32 *){n} = 0;", "z = (s32) {n};", "if (*{n} != 0) {{", "a = b * {n};", "k = {n}(1);", "x = &{n};", "{n} - {n}"]


def use(rng, names):
    n = rng.choice(names)
    u = rng.choice(USES).format(n=n)
    if not u.endswith((";", "{")):
        u = rng.choice(["x = {};", "f({});", "    {};", "if ({}) {{", "return {};"]).format(u)
    return "    " + u


def func(rng, fname, names):
    n_params = rng.randint(0, 3)
    params = []
    for i in range(n_params):
        p = names[i % len(names)]
        params.append(rng.choice(["void *{}", "void *{}", "s32 {}", "void **{}", "u8 *{}", "void * {}", "const void *{}"]).format(p))
    lines = []
    for _ in range(rng.randint(0, 2)):
        n = rng.choice(names)
        lines.append(rng.choice(["    void *{};", "    void *{} = arg0;", "    void *{} = f(1);", "    void *{}; ", "    void **{};", "    s32 {};", "\tvoid *{};"]).format(n))
    for _ in range(rng.randint(0, 5)):
        lines.append(use(rng, names))
        if rng.random() < .15:
            lines.append("    }")
    lines.append("}")
    brace = rng.choice([" {", " {", "{", " { ", ""])
    return f"{rng.choice(['void', 's32', 'static void', 'void *'])} {fname}({', '.join(params)}){brace}\n" + "\n".join(lines) + "\n"


def source(rng):
    names = rng.sample(NAMES, 4)
    out = []
    for _ in range(rng.randint(0, 2)):
        out.append(rng.choice(["extern void *{};", "extern void *{};", "extern u8 *{};", "extern void **{};", "extern s32 {};", " extern void *{};"]).format(rng.choice(NAMES)))
    out.append(func(rng, "func_80001000", names + ["func_80001000"] if rng.random() < .05 else names))
    if rng.random() < .3:
        out.append(func(rng, "func_80003000", names))
    if rng.random() < .2:
        out.append(common.c_text(rng, 4))
    return "\n".join(out)


def rewrite(rng):
    return [source(rng), rng.choice(["func_80001000"] * 6 + ["func_80003000", "missing", "f.nc"])]


STORES = ["((void (*)()) *(s32 *)(arg0 + 4))(1);", "((void (*)()) *(u8 *)(D_80000000))(var_v0 + 1);", "((void (*)()) *(s32 *)(f((a), (b))))(x) = 3;",
          "((void (*)()) *(s16 * *)(a))(b);", "((void (*)()) *(s32 *)(a", "((void (*)()) *(Foo *)(a))((b)", "x = y(z);"]


def stores(rng):
    parts = []
    for _ in range(rng.randint(0, 4)):
        parts.append(rng.choice(STORES) if rng.random() < .7 else common.c_text(rng, 3))
        parts.append(rng.choice(["\n", " ", "\n    "]))
    return ["".join(parts)]


FUNCTIONS = {"void_pointer_arithmetic.rewrite": rewrite, "void_pointer_arithmetic.externs": rewrite, "void_pointer_arithmetic.stores": stores}
