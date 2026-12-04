"""Generators for mask_in_place: the module's glyph printer shape with locals declared at the top and masked operands."""

KINDS = [("u8 *", "tex"), ("u32", "addr"), ("s32", "w"), ("unsigned int", "bits"), ("const u16 *", "p"), ("signed short", "sh")]


def function(rng):
    chosen = rng.sample(KINDS, rng.randint(1, 3))
    decl = ""
    for t, n in chosen:
        sep = "" if t.endswith("*") else " "
        decl += f"    {t}{sep}{n};\n" if t.endswith("*") else f"    {t} {n};\n"
        if not t.endswith("*"):
            pass
    if rng.random() < .1:
        decl += "    ;\n"
    lines = []
    for t, n in chosen:
        ptr = t.endswith("*")
        lines.append(f"    {n} = {rng.choice(['gFont', 'foo()', '3'])};")
        if rng.random() < .5:
            lines.append(f"    {n} += idx * 0xD0;")
        k = rng.choice(["~7", "~ 7", "0xFFF", "255", "0xFF", "~0xF", "7u", "~0x7U", "0x1F"])
        form = rng.choice(["{n} & {k}", "(u32) {n} & {k}", "(u32){n} & {k}", "( u16 ) {n} & {k}", "(unsigned int) {n} & {k}"])
        e = form.format(n=n, k=k)
        r = rng.random()
        if r < .45:
            lines.append(f"    put(0xFD900000, {e});")
        elif r < .6:
            lines.append(f"    put2(({e}) << 12);")
        elif r < .7:
            lines.append(f"    out = {e};")
        elif r < .78:
            lines.append(f"    put({e});")
        elif r < .84:
            lines.append(f"    put3({e}, {n});")
        elif r < .9:
            lines.append(f"    put(1, {e} + 1);")
        else:
            lines.append(f"    put(1, {e}, 2);")
        if rng.random() < .25:
            lines.append(f"    keep({n});")
        if rng.random() < .2:
            lines.append(f"    if (ch >= 0xC0) {{\n        {n} = gFont;\n        put(0xFD900000, (u32) {n} & ~7);\n    }}")
        if rng.random() < .1:
            lines.append(f"    while (ch) {{\n        put(2, {n} & 0xF);\n    }}")
    src = "void glyph(s32 idx, u8 ch) {\n" + decl + "\n" + "\n".join(lines) + "\n}\n"
    r = rng.random()
    if r < .04:
        src = src.replace("{\n", "{\n    volatile s32 vv;\n", 1)
    elif r < .07:
        src = src.replace("put(", "put(&", 1)
    elif r < .1:
        src = src.replace("\n\n", "\n    int zz;\n", 1)
    return src


def args_(rng):
    return [function(rng), rng.choice(["glyph"] * 20 + ["nope"])]


FUNCTIONS = {"mask_in_place.variants": args_}
