"""Generators for callee_prototype_repairs (tests/module_diff.py): prototypes with narrow formals/returns and their calls."""
from . import common
from .wave3_m_common import func


def variants(rng):
    protos, body = [], []
    for callee in rng.sample(["foo", "bar", "baz"], rng.randint(1, 3)):
        ret = rng.choice(["void", "s8", "u16", "s32", "u32", "int", "signed int", "char", "unsigned  char", "unsigned short", "f32"])
        params = rng.choice(["s16 a", "u8 a, s32 b", "void", "", "int a, ...", "unsigned short x, short y", "s32 a, u8", "u8"])
        protos.append(f"{rng.choice(['', 'extern ', 'static '])}{ret} {callee}({params});")
        if rng.random() < .1:
            protos.append(protos[-1])
        v = rng.choice(["temp_v0", "x", "var_s0"])
        site = rng.choice([f"{callee}(1);", f"{v} = {callee}(a, 2);", f"if ({callee}(3) != 0) {{ y = 1; }}", f"while ({callee}(4)) {{ }}",
                           f"y = {callee}(5) + 1;", f"{v} = {callee} (6);\n    z = {v} & 0xFF;", f"{v} = {callee}(7);\n    z = {v} & 0xffff;\n    w = {v} & 0xFF;",
                           f"({callee})(8);", f"g = {callee};"])
        body.append(site)
    pre = "\n".join(protos) + "\n"
    if rng.random() < .15:
        pre = rng.choice(["#ifndef M2C_DEFINES\n#define M2C_FIELD(a,b,c) 0\n#endif\n", "#define X 1\n"]) + pre
    if rng.random() < .1:
        pre += "void foo(s8 q) { }\n"
    if rng.random() < .1:
        body.append(common.c_text(rng, 4))
    name = "func_80001234" if rng.random() < .95 else "missing"
    return [func(rng, "    " + "\n    ".join(body), pre=pre), name]


FUNCTIONS = {"callee_prototype_repairs.variants": variants}
