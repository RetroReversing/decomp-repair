"""Generators for m2c_integer_derefs (tests/module_diff.py): m2c drafts that dereference sums of untyped `s32` locals."""
from . import common

SCALAR_TYPES = ["s32", "s16", "u8", "u16", "f32", "M2C_UNK", "M2C_UNK8", "s8", "u32", "f64", "unsigned int", "int"]
PTR_TYPES = ["u8 *", "s32 *", "void *", "Foo *", "u16 *"]
EXPRS = ["var_v1 + arg1", "arg0", "(arg0 + 4)", "var_v1", "arg1 * 4 + var_v0", "*(var_v1 + 4)", "p + 4", "ptr", "arr", "var_v0 + 0x10",
         "(u8 *) arg0", "M2C_FIELD(arg0, s32 **, 4)", "M2C_FIELD(arg0, u8 *, 4)", "M2C_FIELD(arg0, void **, 4)", "&var_v0", "tbl[2]",
         "s->x", "f(a) + 1", "*arg2", "(s32) var_v0", "var_v1 + (arg1 << 2)", "arg0 - 8"]


def source(rng):
    ind = rng.choice(["    ", "\t"])
    params = rng.sample(["s32 arg0", "s32 arg1", "u8 *p", "s16 arg2", "void *ptr", "f32 arg3"], rng.randint(1, 4))
    out = [f"s32 f({', '.join(params)}) {{"]
    for n in ["var_v0", "var_v1", "temp_a0", "temp_f0"]:
        if rng.random() < .8:
            out.append(f"{ind}{rng.choice(SCALAR_TYPES)} {n};")
    if rng.random() < .5:
        out.append(f"{ind}{rng.choice(PTR_TYPES)}{rng.choice(['arr', 'q', 'ptr'])};")
    if rng.random() < .3:
        out.append(f"{ind}u8 tbl[8];")
    if rng.random() < .1:
        out.append(f"{ind}extern s32 D_80001000;")
    for _ in range(rng.randint(1, 6)):
        e = rng.choice(EXPRS)
        r = rng.random()
        lhs = rng.choice(["temp_a0", "var_v0", "temp_f0", "x", "temp_f2"])
        if r < .35:
            out.append(f"{ind}{lhs} = *({e});")
        elif r < .5:
            out.append(f"{ind}*({e}) = {rng.choice(['temp_a0', 'var_v0', '1', '2.5f', '0', 'temp_f0'])};")
        elif r < .6:
            out.append(f"{ind}{lhs} = (u8) *({e});")
        elif r < .65:
            out.append(f"{ind}{lhs} = *{rng.choice(['var_v1', 'arr', 'p', 'arg0'])};")
        elif r < .7:
            out.append(f"{ind}{lhs} = a * ({e});")
        elif r < .75:
            out.append(f"{ind}if (x) {{ }}\n{ind}*var_v1 = {rng.choice(['3', 'temp_a0'])};")
        elif r < .8:
            out.append(f"{ind}{lhs} = **(u8 **)({e});")
        elif r < .85:
            out.append(f"{ind}{rng.choice(['u16', 's32'])} (*pp)[2];")
        elif r < .9:
            out.append(f"{ind}return *({e});")
        else:
            out.append(f"{ind}{lhs} = *({e}) + *({rng.choice(EXPRS)});")
    if rng.random() < .15:
        out.append(common.c_text(rng, 3))
    out.append("}")
    return "\n".join(out)


def typed(rng):
    return [source(rng), rng.choice(["f"] * 19 + ["g"])]


def declared(rng):
    return typed(rng)


FUNCTIONS = {"m2c_integer_derefs.typed_dereferences": typed, "m2c_integer_derefs.declared": declared}
