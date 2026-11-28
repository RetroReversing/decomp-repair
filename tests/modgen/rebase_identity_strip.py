"""Generators for rebase_identity_strip (tests/module_diff.py): two identity helpers (`base()` returns `&S`, `rebase(a, b)` returns
`(u8 *) &S + (a - (u8 *) b)`) and calls `rebase(X, base())` in a function."""
from . import common

BYTES = ["u8", "s8", "char", "unsigned char", "signed char", "u16"]


def helpers(rng, sym="gSlots", base="inline_fn234", rebase="inline_fn2"):
    ty = rng.choice(BYTES[:5] if rng.random() < .9 else BYTES)
    ty2 = ty if rng.random() < .9 else rng.choice(BYTES)
    cast = rng.choice(["(u8 *) ", "(void *)", "", "(s32 *) ", "( u8* )"])
    bsym = sym if rng.random() < .92 else "gOther"
    b = f"static inline u8 *{base}(void) {{ return {cast}&{bsym}; }}\n"
    ps = rng.choice([f"u8 *a, u8 *b", "u8 * a, u8 * b", "void *a, void *b", "u8 *b, u8 *a", "u8 *a"])
    r = f"static inline u8 *{rebase}({ps}) {{ return ({ty} *) &{sym} + (a - ({ty2} *) b); }}\n"
    if rng.random() < .1:
        r = r.replace("static inline", "inline static")
    if rng.random() < .1:
        b = b.replace("(void)", "()")
    return b + r


def call(rng, sym="gSlots", base="inline_fn234", rebase="inline_fn2"):
    arg = rng.choice(["p", "p + 4", "foo(1, 2)", "(u8 *) q", "x[2]", "inline_fn2(p, inline_fn234())"])
    second = rng.choice([f"{base}()", f"{base}( )", f"&{sym}", f"(u8 *)&{sym}", f"((u8*)&{sym})", f"&other", f"{base}(1)", "(&gSlots)", f"other()"])
    return f"{rebase}({arg}, {second})"


def args(rng):
    sym = "gSlots"
    hdr = helpers(rng) if rng.random() < .5 else ""
    inline = helpers(rng) if rng.random() < .5 or not hdr else ""
    body = "\n".join(f"    r{i} = {call(rng)};" for i in range(rng.randint(0, 4)))
    if rng.random() < .15:
        body += f"\n    z = (u8 *) &gSlots + ({call(rng)} - (u8 *) base());"
    if rng.random() < .1:
        body += "\n    " + common.c_text(rng, 4)
    name = "func_80001234" if rng.random() < .95 else "missing"
    src = inline + f"void func_80001234(void) {{\n{body}\n}}\n"
    return [src, name, hdr]


FUNCTIONS = {"rebase_identity_strip.variants": args}
