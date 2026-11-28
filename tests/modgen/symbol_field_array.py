"""Generators for symbol_field_array (tests/module_diff.py): m2c drafts that store through M2C_FIELD(&table, T *, k)."""
from . import common

SYMS = ["D_800FA198", "D_800FA200", "tbl", "D_80100000"]
ELEMS = ["M2C_UNK", "s32", "M2C_UNK32", "u8", "s16", "f32", "unsigned int", "s32 *", "Foo", "M2C_UNK16", "u16", "s64", "f64", "char", "unsigned  short", "u8 **", "s32  *"]
OFFS = ["0", "4", "8", "0xC", "0x10", "2", "6", "0x14", "12", "16", "1", "0X20", "007", "0x8", "24", "9999999999999999999999"]
DECLS = ["extern M2C_UNK *{s};", "extern s32 {s};", "extern u8 {s}; /* c */", "  extern s16 {s} ;", "extern Foo {s};", "extern s32 *{s};", "extern u8 {s}[];", "extern f32\t{s};",
         "extern unsigned int {s};"]


def access(rng, sym, elem, offs):
    e = rng.choice([elem, elem, rng.choice(ELEMS)]) if rng.random() < .05 else elem
    return f"M2C_FIELD(&{sym}, {e}{rng.choice([' *', ' *', '*', '  *', ' * '])}, {rng.choice(offs)})"


def source(rng):
    out = []
    used = rng.sample(SYMS, rng.randint(1, 3))
    plans = {}
    for s in used:
        elem = rng.choice(ELEMS)
        size = {"u8": 1, "char": 1, "s16": 2, "u16": 2, "s64": 8, "f64": 8}.get(elem, 4)
        offs = rng.choice([[str(size * i) for i in range(6)], [hex(size * i) for i in range(1, 7)]] * 4 + [OFFS])
        plans[s] = (elem, offs)
        if rng.random() < .9:
            out.append(rng.choice(DECLS).format(s=s))
    body = []
    for _ in range(rng.randint(2, 10)):
        s = rng.choice(used)
        elem, offs = plans[s]
        k = rng.random()
        if k < .85:
            body.append(rng.choice(["{a} = p;", "x = {a};", "{a} = {b};", "foo({a});"]).format(a=access(rng, s, elem, offs), b=access(rng, s, elem, offs)))
        elif k < .9:
            body.append(rng.choice(["p = &{s};", "p = (s8 *)&{s} + 4;", "x = {s};", "y = {s}.f;", "z = &{s}[1];", "w = {s}->q;"]).format(s=s))
        else:
            body.append(common.c_text(rng, 3))
    out.append("void func_80001000(void) {\n    " + "\n    ".join(body) + "\n}")
    if rng.random() < .2:
        out.append("void func_80002000(void) {\n    x = " + access(rng, used[0], plans[used[0]][0], plans[used[0]][1]) + ";\n}")
    return "\n".join(out) + "\n"


def variants(rng):
    return [source(rng), rng.choice(["func_80001000"] * 6 + ["func_80002000", "missing"])]


FUNCTIONS = {"symbol_field_array.variants": variants}
