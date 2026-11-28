"""Generators for integer_first_call_address (tests/module_diff.py): `f(k + base)` with a byte-pointer local, varied."""
from . import common

PTR_T = ["u8", "s8", "char", "unsigned char", "signed char", "unsigned  char", "u16", "void"]
INT_T = ["s32", "u32", "int", "u8", "short", "unsigned", "unsigned int", "long int", "size_t", "f32", "char"]


def variants(rng):
    names = ["base", "k", "p", "q", "n", "i"]
    decls = []
    ptrs = rng.sample(names, rng.randint(1, 2))
    for n in names[:]:
        if n in ptrs:
            decls.append(f"    {rng.choice(PTR_T[:5] * 3 + PTR_T)} *{n}{rng.choice([';', ' = 0;', ',', ')'])}")
        elif rng.random() < .6:
            decls.append(f"    {rng.choice(INT_T[:9] * 2 + INT_T)} {n}{rng.choice([';', ' = 1;', ' ;'])}")
    rng.shuffle(decls)
    decls = decls[:rng.randint(2, 6)]
    calls = []
    for _ in range(rng.randint(1, 6)):
        a, b = rng.sample(names, 2)
        calls.append(rng.choice([f"    f({a} + {b});", f"    g(1, {a}+{b});", f"    g({a} + {b}, 2);", f"    x = {a} + {b};",
                                  f"    f(({a}) + {b});", f"    g({a}  +  {b} , {b});", f"    h({a} + {b} + 1);"]))
    body = "\n".join(decls + calls + ([common.c_text(rng, 4)] if rng.random() < .15 else []))
    src = "void func_80001000(void)\n{\n" + body + "\n}\n"
    return [src, rng.choice(["func_80001000"] * 9 + ["missing"])]


FUNCTIONS = {"integer_first_call_address.variants": variants}
