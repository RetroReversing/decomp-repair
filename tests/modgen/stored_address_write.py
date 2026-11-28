"""Generators for stored_address_write (tests/module_diff.py): `LV = &S; S = V;` pairs with extern scalar declarations."""
from . import common

NAMES = ["func_80001000", "setup", "f"]
SYMS = ["D_801D59B2", "sym", "G"]


def pair(rng):
    s = rng.choice(SYMS)
    lv = rng.choice(["slots[id].data", "p->q", "a", "x.y.z", "a[1][2]", "b [i]", "%s->m" % s, "tab[%s]" % s, "arr [ 3 ]", "a - > b"])
    sep = rng.choice([" ", "\n    ", "", "  "])
    w = rng.choice([s, s, s, rng.choice(SYMS)])
    op = rng.choice(["=", "=", "==", "= "])
    return f"{lv} = &{s};{sep}{w} {op} 0;"


def variants(rng):
    name = rng.choice(NAMES)
    decls = [f"extern {rng.choice(['u8', 's32', 'volatile s16', 'unsigned char', 'f32', 'char', 'void *', 'struct S', 'unsigned long'])} {s};" for s in rng.sample(SYMS, rng.randint(0, 3))]
    body = [rng.choice([pair(rng), pair(rng), "x = 1;", common.c_text(rng, 3)]) for _ in range(rng.randint(0, 6))]
    src = "\n".join(decls) + "\nvoid %s(void) {\n  %s\n}\n" % (name, "\n  ".join(body))
    header = rng.choice(["", "", "extern u16 %s;\n" % rng.choice(SYMS), "extern double %s;" % rng.choice(SYMS)])
    if rng.random() < .05:
        src = common.c_text(rng, 6)
    return [src, name, header]


FUNCTIONS = {"stored_address_write.variants": variants}
