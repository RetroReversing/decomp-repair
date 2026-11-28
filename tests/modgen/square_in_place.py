"""Generators for square_in_place (tests/module_diff.py): distance tests squaring local differences, with loops, gotos and rereads mixed in."""


def stmt(rng, dx, dy):
    return rng.choice([
        f"func(((u32) ({dx} * {dx}) >> 12) + ((u32) ({dy} * {dy}) >> 12));",
        f"if ((({dx} * {dx}) + ({dy} * {dy})) < 100) {{",
        f"r = ( {dx} *{dx} ) + 1;",
        f"func(({dx} * {dx}), ({dx} * {dx}));",
        f"func(({dx} * {dy}));",
        f"else r = ({dx} * {dx});",
        f"for (i = 0; i < ({dx} * {dx}); i++) {{",
        f"r = ({dx} * {dx}) + {dx};",
    ])


def source(rng):
    dx, dy = rng.sample(["dx", "dy", "a", "dz", "d"], 2)
    ty = lambda: rng.choice(["s32", "s32", "u32", "int", "long", "f32", "s16"])
    decls = f"    {ty()} {dx};\n    {ty()} {dy};\n    s32 r;\n    s32 i;\n"
    if rng.random() < .08:
        decls += "    volatile s32 v;\n"
    body = decls + f"    {dx} = a1 - b1;\n    {dy} = a2 - b2;\n"
    s = stmt(rng, dx, dy)
    wrap = rng.random()
    if wrap < .15:
        body += f"    while (n--) {{\n        {s}\n    }}\n"
    elif wrap < .3:
        body += f"top:\n    {s}\n" + ("    }\n" if s.endswith("{") else "") + "    if (r) goto top;\n"
    elif wrap < .4:
        body += f"    do {{\n        {s}\n    }} while (0);\n"
    else:
        body += f"    {s}\n" + ("    }\n" if s.endswith("{") else "")
    if rng.random() < .25:
        body += f"    consume({dx});\n"
    if rng.random() < .15:
        body += f"    consume({dy});\n"
    return "void f(void) {\n" + body + "}" + rng.choice(["", "\n"])


def variants(rng):
    return [source(rng), rng.choice(["f"] * 9 + ["g"])]


FUNCTIONS = {"square_in_place.variants": variants}
