"""Generators for unsigned_counter_float_cast.variants: float conversions of unsigned locals and parameters."""
from . import common

VARS = ["var_t4", "i", "count", "arg1", "n", "k"]
UTYPES = ["u32", "unsigned", "unsigned int", "unsigned long", "register u32", "s32", "u16", "int"]


def conv(rng, v):
    t = rng.choice(["f32", "f64", "float", "double"])
    sp = rng.choice(["", " "])
    tail = rng.choice([";"] * 8 + ["->x;", "[1];", "(3);", ".y;", " + 1;", " ->z;"])
    return f"x = ({sp}{t}{sp}){sp}{v}{tail}"


def source(rng):
    vs = rng.sample(VARS, rng.randint(1, 4))
    ptype = {v: rng.choice(UTYPES[:5] * 2 + UTYPES[5:]) for v in vs}
    params, decls = [], []
    for v in vs:
        t = ptype[v]
        if rng.random() < .3 and not t.startswith("register"):
            params.append(f"{t} {v}")
        else:
            decls.append(f"    {t} {v}{rng.choice([';', ';', ' = 0;', ', zz;'])}")
    body = []
    for _ in range(rng.randint(1, 8)):
        if rng.random() < .85:
            body.append("    " + conv(rng, rng.choice(vs)))
        else:
            body.append("    " + common.c_text(rng, 4))
    sig = ", ".join(params) or "void"
    head = rng.choice(["", "", "#define Q 1\n"]) if rng.random() < .05 else ""
    return head + f"void f({sig}) {{\n" + "\n".join(decls + body) + "\n}\n"


def variants(rng):
    args = [source(rng), "f" if rng.random() < .95 else "g"]
    if rng.random() < .3:
        args.append("")
    return args


FUNCTIONS = {"unsigned_counter_float_cast.variants": variants}
