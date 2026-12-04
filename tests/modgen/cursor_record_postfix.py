"""Generators for cursor_record_postfix (tests/module_diff.py): m2c display-list writers with a global byte cursor."""
from .common import mutate


def access(rng, p, off, form):
    t = rng.choice(["s32", "u32", "f32", "s32", "u32", "int"])
    if form == 0:
        return f"M2C_FIELD({p}, {t} *, {off})"
    if form == 1:
        return f"*({t} *)({p} + {off})" if off else f"*({t} *)({p})"
    if form == 2:
        return f"(({t} *) {p})[{off // 4}]"
    if form == 3:
        return f"*(({t} *) (((char *) {p}) + {off}))"
    return f"(((Field_{t} *) (((char *) {p}) + {off}))->v)"


def args(rng):
    g = rng.choice(["G", "gp"])
    p = rng.choice(["p", "cur"])
    k = rng.choice([8, 8, 8, 4, 16, 12, 6, 64, 0])
    ktxt = rng.choice([str(k), hex(k), f"{k}U", "08"] if rng.random() < .1 else [str(k)])
    ty = rng.choice(["void *", "char *", "u8 *", "s32", "Foo *", "int", "u32"])
    n_pairs = rng.choice([1, 1, 1, 2])
    body = []
    form = rng.randint(0, 4)
    for _ in range(n_pairs):
        step = rng.choice([f"{g} += {ktxt};", f"{g} = {g} + {ktxt};", f"{g} = {p} + {ktxt};", f"{g} = (void *) ({p} + {ktxt});", f"{g} += 4;"])
        gap = rng.choice(["", "", "", "M2C_FIELD(%s, s32 *, 0) = 1;" % p, "x = 2;", f"{g} = 0;", "foo();"])
        body.append(f"{p} = {g}; {gap} {step}")
        for off in range(0, max(k, 4), 4):
            if rng.random() < .85:
                body.append(access(rng, p, off, form if rng.random() < .8 else rng.randint(0, 4)) + f" = {rng.choice(['0xFA000000', 'word', '1'])};")
        if rng.random() < .2:
            body.append(f"use({p});")
        if rng.random() < .15:
            body.append(f"y = {access(rng, p, 0, form)};")
    local = f"{rng.choice(['void *', 's32', 'u8 *', 'Foo *'])}{p};"
    src = f"extern {ty}{g};\nvoid f(s32 word) {{\n    {local}\n    s32 x, y;\n    " + "\n    ".join(body) + "\n}\n"
    if rng.random() < .3:
        g2 = "H"
        src = src.replace("extern", f"extern {ty}{g2};\nextern", 1)
    src = mutate(rng, src, [("extern", "extern static"), ("void f", "int g(void) { return G; }\nvoid f"), (f"{p} = {g};", f"{p} = {g}; {g};"),
                            ("word", "(s32) word"), ("s32 x, y;", "s32 x; s32 y;"), ("{\n    ", "{\n    s32 CursorRec8;\n    "), (" = ", " == ")])
    header = rng.choice(["", "", "", f"extern {ty}{g};", "typedef int T;\n"])
    return [src, rng.choice(["f"] * 9 + ["g"]), header]


FUNCTIONS = {"cursor_record_postfix.variants": args}
