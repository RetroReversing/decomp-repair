"""Generators for narrow_count_copy_repairs (tests/module_diff.py)."""
NAMES = ["count", "voices", "n_active", "gCount", "limit"]
TYPES = ["u8", "u16", "unsigned char", "unsigned short", "s32", "u32", "int"]


def args(rng):
    names = rng.sample(NAMES, rng.randint(1, 3))
    decls = "".join(f"extern {rng.choice(TYPES)} {n};\n" for n in names)
    body = ["  s32 i;"] + ([f"  s32 {names[0]}_count;"] if rng.random() < .1 else [])
    if rng.random() < .1:
        body = []
    for _ in range(rng.randint(1, 4)):
        n = rng.choice(names + ["other"])
        t = rng.choice([f"if (((s32) {n}) > 0)", f"if (((s32) {n}) >= 1)", f"if (((s32) {n}) > 1)", f"if ({n} > 0)"])
        ind = rng.choice(["  ", "    ", "\t"])
        body.append(ind + t)
        body.append(ind + "{")
        body.append(ind + "  i = 1;")
        body.append(ind + "}")
    src = "void handler(void)\n{\n" + "\n".join(body) + "\n}\n"
    head = ""
    if rng.random() < .5:
        head, decls = decls, ""
    return [decls + src, rng.choice(["handler"] * 15 + ["nope"]), head]


FUNCTIONS = {"narrow_count_copy_repairs.variants": args}
