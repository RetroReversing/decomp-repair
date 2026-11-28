"""Generators for table_base_local: `p = &T[i];` as a statement or in a comma list, with `extern ty T[]` in the header or the source."""
from .wave3_m_common import func

TYPES = ["int", "unsigned char", "const short", "s32", "struct Foo", "u16"]


def site(rng, p, t, i):
    form = rng.randrange(6)
    if form == 0:
        return f"if (*lp != NULL && ({p} = &{t}[{i}], *{p} > 0)) {{\n        foo({p});\n    }}"
    if form == 1:
        return f"{p} = &{t}[{i}];\n    foo({p});"
    if form == 2:
        return f"foo(({p} = &{t}[{i} * 2 + 1], 1));"
    if form == 3:
        return f"{p} = &{t}[{i}] + 1;"
    if form == 4:
        return f"x = ({p} = &{t}[bar({i})], {p});"
    return f"{p} = &{t}[{p}];"


def variants(rng):
    ty = rng.choice(TYPES)
    p = rng.choice(["p", "q", "slot"])
    idx = rng.choice(["i", "idx", "arg0", "i + 1", "(i)"])
    decl = f"extern {ty} T[];"
    where = rng.randrange(4)
    header = decl + "\n" if where == 0 else ("extern int U[4];\n" if where == 1 else "")
    pre = decl + "\n" if where >= 2 else ""
    body_decl = rng.choice([f"    {ty} *{p};\n", f"    {ty} *{p}, *r;\n", f"    {ty} {p};\n", ""])
    sites = "\n    ".join(site(rng, p, rng.choice(["T", "T", "U"]), idx) for _ in range(rng.randint(1, 3)))
    body = "    int i;\n" + body_decl + "    " + sites + "\n    return 0;"
    if rng.random() < .05:
        body = body.replace("foo", "tab1", 1)
    src = pre + func(rng, body)
    return [src, "func_80001234" if rng.random() < .97 else "nothere", header]


FUNCTIONS = {"table_base_local.variants": variants}
