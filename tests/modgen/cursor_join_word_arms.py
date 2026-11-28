"""Generators for cursor_join_word_arms: arms that take a display-list command (`t = *gfx; *gfx = t + 8;`), assign `v = &D_a;` and a joined
`*(u8 **)((u8 *)(*gfx) + 4) = v;` after them."""
NAME = "func_80001234"


def arm(rng, v, cursor, k):
    take = rng.choice(["    {t} = *{c};\n    *{c} = {t} + {k};\n", "    {t} = *{c};\n    do {{\n    *{c} = {t} + {k};\n", "    {t} = *{c};\n    *{c} = {t} + {k};\n"])
    if "do {" in take:
        take = "    {t} = *{c}; do {{ *{c} = {t} + {k};\n"
    return take.format(t=rng.choice(["t", "t", "t2"]), c=cursor, k=k) + f"    *(s32 *){rng.choice(['t', 't2'])} = 0x06000000;\n    {v} = {rng.choice(['&D_a', '&D_b', 'x'])};\n"


def variants(rng):
    v = rng.choice(["v", "val"])
    cursor = rng.choice(["gfx", "gfx", "dl"])
    k = rng.choice(["8", "0x8", "16", "8", "4", "0x10", "8"] + ["010"] * (rng.random() < .04))
    at = rng.choice(["4", "0x4", "8", "4", "0", "4"] + ["04"] * (rng.random() < .04))
    arms = []
    for i in range(rng.randint(1, 3)):
        a = arm(rng, v, cursor if rng.random() < .93 else "other", k)
        arms.append(f"    if (a == {i}) {{\n{a}    }}\n")
    join = f"    *(u8 **)((u8 *)(*{cursor}) + {at}) = {v};\n"
    if rng.random() < .1:
        join = f"    *(u8 **)((u8 *) *{cursor} + {at}) = {v};\n"
    if rng.random() < .2:
        join += join
    decl = rng.choice([f"    u8 *{v};\n", f"    s32 {v};\n", f"    u32 {v};\n", ""])
    extra = rng.choice([""] * 6 + [f"    use({v});\n"])
    head = rng.choice(["void %s(Gfx **gfx) {", "s32 %s(void)\n{"]) % NAME
    return [head + "\n" + decl + "".join(arms) + join + extra + "}\n", NAME if rng.random() < .96 else "other", rng.choice(["", "x"])]


FUNCTIONS = {"cursor_join_word_arms.variants": variants}
