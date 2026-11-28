"""Generators for late_aggregate_scope (tests/module_diff.py)."""
from . import common
from .wave3_m_common import func


def variants(rng):
    decls = []
    arrays = rng.sample(["u8 buf[8];", "s32 tab[4];", "struct Foo arr[2];", "const u8 k[3];", "unsigned char  z [ 16 ] ;", "f32 v[3];"], rng.randint(1, 3))
    names = [a.replace("[", " [").split()[-2] if False else None for a in arrays]
    anames = []
    for a in arrays:
        n = a.split("[")[0].split()[-1]
        anames.append(n)
    scalars = rng.sample(["s32 x;", "u32 y;", "volatile s32 w;", "register s32 r;", "s32 q;"], rng.randint(1, 2))
    snames = [s.rstrip(";").split()[-1] for s in scalars]
    decls = arrays + scalars
    rng.shuffle(decls)
    body = ["    " + d for d in decls]
    if rng.random() < .8:
        body.append(f"    {rng.choice(['foo', 'bar'])}({rng.choice(['&', '(s32 *)&', 'a & ', '&&'])}{rng.choice(snames)});")
    if rng.random() < .2:
        body.append(f"    {anames[0]}[0] = 1;")
    use = lambda n: rng.choice([f"{n}[0] = 1;", f"bar({n});", f"{n}[1] = {n}[2];", f"use({n}, 3);"])
    inner = [use(n) for n in anames if rng.random() < .9]
    kind = rng.randint(0, 5)
    if kind == 0:
        body += ["    if (c) {", "        a = 1;"] + ["        " + u for u in inner] + ["    }"]
    elif kind == 1:
        body += ["    while (c) {", "        a = 1;", "        if (d) {"] + ["            " + u for u in inner] + ["        }", "    }"]
    elif kind == 2:
        body += ["    if (c) { a = 1; " + " ".join(inner) + " }"]
    elif kind == 3:
        body += ["    if (c) {", "        a = 1;", "    } else {"] + ["        " + u for u in inner] + ["    }"]
    elif kind == 4:
        body += ["    switch (c) {", "    case 1:", "        a = 1;", "        break;", "    default:"] + ["        " + u for u in inner] + ["    }"]
    else:
        body += ["    for (i = 0; i < 3; i++) {"] + ["        " + u for u in inner] + ["    }"]
    if rng.random() < .05:
        body.append("    goto out;")
    if rng.random() < .1:
        body.append(common.c_text(rng, 2))
    src = func(rng, "\n".join(body))
    return [src, "func_80001234" if rng.random() < .96 else "x"]


FUNCTIONS = {"late_aggregate_scope.variants": variants}
