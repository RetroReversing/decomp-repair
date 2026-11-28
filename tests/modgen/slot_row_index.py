"""Generators for slot_row_index (tests/module_diff.py): an offset local `off = slot * 4;`, a pointer `ps = (T **)((char *)TAB + off);` and `*(T **)((char *)ARR + k * 16 + off)` row reads."""


def args(rng):
    t = rng.choice(["Obj", "u32", "struct Foo"])
    scale = rng.choice(["4", "4", "4", "0x4", "8", "0", "04"])
    tab, arr = rng.choice([("TAB", "ARR"), ("tab", "rows")])
    use_ptr = rng.random() < .75
    n_rows = rng.choice([0, 1, 1, 2, 3])
    width = rng.choice(["16", "0x10", "12", "32", "8"])
    decls = [f"extern {t} *{tab}[];"] if rng.random() < .9 else []
    decls.append(rng.choice([f"extern {t} *{arr}[];", f"extern {t} * {arr}[ ];", f"extern {t} {arr}[];", f"extern {t} *{arr}[2];"]))
    local = ["    int off;"] + ([f"    {t} **ps;"] if use_ptr else []) + ["    int i;"]
    body = [f"    off = slot * {scale};"]
    if rng.random() < .1:
        body[0] = "    off = slot * k;"
    if use_ptr:
        body.append(rng.choice([f"    ps = ({t} **)((char *){tab} + off);", f"    ps = ({t} **)((char *){tab} + off);", f"    ps = off + &{tab};", f"    ps = ({t}**) ( (char*) {tab} + off ) ;"]))
    loop = ["    while (i < 3) {"]
    for _ in range(rng.randint(0, 3)):
        if use_ptr and rng.random() < .6:
            loop.append(rng.choice(["        use(*ps);", "        q = * ps;", "        use(ps);" if rng.random() < .15 else "        use(*ps);"]))
        if n_rows:
            row = f"*({t} **)((char *){arr} + k * {width} + off)"
            loop.append(rng.choice([f"        z = {row};", f"        {row} = 0;", f"        use({row});"]))
    if rng.random() < .15:
        loop.append("        w = off;")
    loop.append("        i++;")
    loop.append("    }")
    if rng.random() < .1:
        body.insert(1, "    #define X 1")
    src = "\n".join(decls) + "\nvoid f(int slot, int k) {\n" + "\n".join(local + body + loop) + "\n}\n"
    return [src, "f" if rng.random() < .95 else "zz"]


FUNCTIONS = {"slot_row_index.variants": args}
