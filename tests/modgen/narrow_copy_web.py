"""Generators for narrow_copy_web.variants: m2c's `kind = save->kind; temp = kind; if (temp == 2) ...; temp = 0;` webs, with the byte read from members
of narrow, wide and mixed declared types, from casts and masks, and a scratch that is reassigned, read-modified or has its address taken."""

MEMBERS = [("u8", "kind"), ("s16", "half"), ("s32", "wide"), ("u16", "short_f"), ("char", "c"), ("unsigned char", "uc")]


def src(rng):
    mem = rng.sample(MEMBERS, 3)
    fields = "".join(f"    {t} {n};\n" for t, n in mem)
    if rng.random() < .15:
        fields += "    s32 half;\n"
    kind_decl = rng.choice(["s32", "s32", "u8", "u16", "int"])
    byte_expr = rng.choice([
        f"save->{mem[0][1]}", f"save->{mem[1][1]}", f"save->{mem[2][1]}", "(u8) n", "(unsigned short) n", "n & 0xFF", "n & 0xFFFF",
        "(s16) save->wide", "func(n)", "n"])
    wide = rng.choice(["s32", "int", "s32", "u8"])
    if rng.random() < .6:  # the shape the family exists for: a narrow member, a wide scratch, a second web
        mem[0] = rng.choice([("u8", "kind"), ("s16", "half"), ("u16", "short_f")])
        fields = "".join(f"    {t} {n};\n" for t, n in mem)
        byte_expr, wide, kind_decl = f"save->{mem[0][1]}", "s32", rng.choice(["s32", "u8"])
        body = [f"kind = {byte_expr};", "temp = kind;", f"if (temp == {rng.randint(0, 3)}) {{\n        temp = 0;\n        use(D[temp]);\n    }} else {{\n        use(D[temp]);\n    }}"]
        if rng.random() < .8:
            body.append(f"temp = {rng.randint(1, 9)};")
    else:
        body = [f"kind = {byte_expr};", "temp = kind;"]
    for _ in range(rng.randint(0, 3)):
        r = rng.random()
        if r < .3:
            body.append(f"if (temp == {rng.randint(0, 3)}) {{\n        use(1);\n    }} else {{\n        use(D[temp]);\n    }}")
        elif r < .45:
            body.append("temp = 0;")
        elif r < .6:
            body.append("while (temp < 4) {\n        use(temp);\n        temp++;\n    }")
        elif r < .7:
            body.append(rng.choice(["temp += 2;", "temp++;", "use(&temp);", "temp = n;", "temp = kind;"]))
        elif r < .8:
            body.append(f"if (n > {rng.randint(0, 2)}) {{\n        temp = {rng.randint(0, 9)};\n    }}")
        elif r < .85:
            body.append(rng.choice(["goto end;", "end:", "temp = (temp > 3);"]))
        else:
            body.append("use(temp);")
    text = (f"struct S {{\n{fields}}};\n\nvoid f(struct S *save, s32 n) {{\n    {kind_decl} kind;\n    {wide} temp;\n"
            + "".join(f"    {b}\n" for b in body) + "}\n")
    if rng.random() < .04:
        text = text.replace("    s32 n", "    volatile s32 n")
    return text


def args(rng):
    return [src(rng), rng.choice(["f"] * 24 + ["nope"])]


FUNCTIONS = {"narrow_copy_web.variants": args}
