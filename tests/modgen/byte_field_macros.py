"""Generators for byte_field_macros (tests/module_diff.py): `#define F(b, o) (*(T *)((u8 *)(b) + (o)))` accessors and their uses."""
from . import common

TYPES = ["s32", "u16 *", "struct Foo", "unsigned int", "f32", "s16", "void *"]
BYTES = ["char", "u8", "s8", "unsigned char", "unsigned  char", "s32"]


def define(rng, name):
    t, b = rng.choice(TYPES), rng.choice(BYTES)
    p = rng.choice([("base", "off"), ("a", "b"), ("x", "x"), ("p", "BASE"), ("OFFSET", "BASE")])
    sp = rng.choice(["", " ", "  "])
    body = f"(*({t} *)(({b} *)({p[0]}) + ({p[1]})))"
    if rng.random() < .2:
        body = rng.choice([f"(*({t} *)(({b} *)({p[0]}) + {p[1]}))", f"*({t} *)(({b} *)({p[0]}) + ({p[1]}))", f"(*({t}*)(({b}*)( {p[0]} )+( {p[1]} ) ))",
                           f"(*({t} *)(({b} *)({p[1]}) + ({p[0]})))", f"(*({t} *)(({b} *)({p[0]}) + ({p[1]}) # x))"])
    head = f"{rng.choice(['', ' '])}#{rng.choice(['', ' '])}define {name}({p[0]},{sp}{p[1]}) {body}"
    if rng.random() < .05:
        head = f"#define {name}(a) (a)"
    return head


def use(rng, name):
    base = rng.choice(["p", "obj->x", "(q + 1)", "f(a, b)", "arr[1]", "g(x,y)"])
    off = rng.choice(["0x10", "4", "i * 2", "(k + 1)", "h(1)"])
    s = f"{name}({base}, {off})"
    return rng.choice([f"    {s} = 1;", f"    x = {s} + {s};", f"    y = {s}\n    + 1;", f"    {s}({base}, {off});", f"    z = {name}({base});", f"    w = {name}({base}, {off}, 3);",
                       f"    v = {name}( {base} ,\t{off} );", f"    // {s}\n    u = 2;", f'    s = "{s}";', f"    t = {name} ({base}, {off});", f"    q = {name}(a[1,2], b);"])


def variants(rng):
    names = rng.sample(["FIELD", "BYTE_AT", "G", "PTR"], rng.randint(1, 3))
    defs = [define(rng, n) for n in names]
    if rng.random() < .1:
        defs.append(defs[0])
    hdr_defs, src_defs = [], []
    for d in defs:
        (hdr_defs if rng.random() < .4 else src_defs).append(d)
    uses = [use(rng, rng.choice(names + ["OTHER"])) for _ in range(rng.randint(0, 6))]
    src_lines = src_defs + ["void f(void) {"] + uses + ["}"]
    if rng.random() < .3:
        src_lines = uses[:1] + src_lines
    if rng.random() < .08:
        src_lines.insert(0, rng.choice(["#include <x.h>", "#ifdef A", "#if 1", "#undef G", "#pragma once", "#define N 1"]))
    if rng.random() < .05:
        src_lines.insert(0, rng.choice(["__LINE__", "a ?? b", "x \\", "%: define"]))
    src = "\n".join(src_lines)
    header = "\n".join(hdr_defs)
    if rng.random() < .08:
        src += "\n" + common.c_text(rng, 4)
    return [src, header]


FUNCTIONS = {"byte_field_macros.expand": variants}
