"""Generators for word_temp_block_copy (tests/module_diff.py): runs of `t = *(s32 *)(p + K);` loads followed by the matching `*(s32 *)(q + K2) = t;` stores, in the module's access spellings, with damaged runs (wrong strides, reused temporaries, temporaries read elsewhere)."""


def access(rng, base, off, kind):
    off_s = rng.choice([hex(off), hex(off).upper().replace("0X", "0x"), str(off)])
    word = rng.choice(["s32"] * 6 + ["u32", "volatile s32", "int", "M2C_UNK"])
    if kind == 0 or (kind == 3 and off):
        return f"*({word} *)({base} + {off_s})"
    if kind == 1:
        return f"M2C_FIELD({base}, {word} *, {off_s})"
    if off == 0:
        return f"*({word} *){base}"
    return f"*({word} *)({base} + {off_s})"


def run(rng, ind, tag):
    n = rng.choice([2, 3, 3, 4, 6])
    sbase, dbase = rng.choice([0, 4, 0xDA4, 0x10]), rng.choice([0, 0x75C, 8, 0x24])
    kind = rng.choice([0, 0, 1, 3])
    temps = [f"v{tag}{k}" for k in range(n)]
    if rng.random() < .1:
        temps[-1] = temps[0]
    lines = []
    sb = rng.choice(["p", "src", "q"])
    db = rng.choice(["a", "dst", "p"])
    for k, t in enumerate(temps):
        off = sbase + 4 * k + (4 if rng.random() < .03 else 0)
        cast = rng.choice(["", "", "(s32) "])
        lines.append(f"{ind}{t} = {cast}{access(rng, sb, off, kind)};")
    stores = []
    for k, t in enumerate(temps):
        off = dbase + 4 * k + (4 if rng.random() < .03 else 0)
        stores.append(f"{ind}{access(rng, db, off, kind)} = {rng.choice(['', '', '(s32) '])}{t};")
    if rng.random() < .1:
        stores = stores[:-1]
    if rng.random() < .1:
        stores[0], stores[-1] = stores[-1], stores[0]
    return lines + stores


def args(rng):
    name = rng.choice(["f"] * 9 + ["Foo::bar"])
    ind = rng.choice(["    ", "    ", "\t"])
    body = []
    for i in range(rng.randint(1, 3)):
        body += run(rng, ind if rng.random() < .9 else ind + "  ", i)
        body.append(rng.choice([f"{ind}x += 1;", f"{ind}g(v00);", f"{ind}s32 v00;", f"{ind}", f"{ind}if (x) {{"] if rng.random() < .4 else [f"{ind}y = 2;"]))
    decl = "".join(f"    s32 v{t}{k};\n" for t in range(3) for k in range(6) if rng.random() < .5)
    src = f"void {name}(char *p, char *a) {{\n{decl}{chr(10).join(body)}\n}}\n"
    return [src, name if rng.random() < .95 else "g"]


FUNCTIONS = {"word_temp_block_copy.variants": args}
