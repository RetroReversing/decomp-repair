"""Generators for frame_write_alias_split (tests/module_diff.py): frame-struct member writes with neighbouring statements that
dereference a pointer at a constant offset."""


def access(rng):
    ty = rng.choice(["s32", "s16", "u16", "s32", "unsigned int", "u8", "unsigned  short", "void *", "s32 *", "foo_t", "f32"])
    off = rng.choice(["0x3C", "0x34", "8", "0x38", "52", "0x35", "0x3c", "0x1"] + ["010"] * (rng.random() < .02))
    ptr = rng.choice(["p", "q", "p", "(*p)", "locals", "(*q)"])
    return f"*(({ty} *) (((char *) {ptr}) + {off}))"


def args(rng):
    ind = "    "
    members = rng.sample([("s32", "sp30"), ("s16", "sp34"), ("u8", "sp36"), ("f32", "sp38"), ("s32", "sp3c[2]"), ("char", "pad[3]"),
                          ("u16", "sp48"), ("unsigned int", "sp4c")], rng.randint(1, 5))
    decl = " ".join(f"{t} {n};" for t, n in members)
    if rng.random() < .04:
        decl += " struct inner z;"
    names = [n.split("[")[0] for _, n in members] + ["nope"]
    lines = []
    for _ in range(rng.randint(2, 7)):
        r = rng.random()
        m = rng.choice(names)
        if r < .35:
            op = rng.choice(["=", "=", " = ", "+=", "|=", "<<=", "=="])
            lines.append(f"{ind}locals.{m} {op} 1;")
        elif r < .45:
            lines.append(f"{ind}x = locals.{m};")
        elif r < .65:
            lines.append(f"{ind}tmp = {access(rng)};")
        elif r < .75:
            lines.append(f"{ind}{access(rng)} = v;")
        elif r < .82:
            lines.append(f"{ind}if (v) {{\n{ind}    locals.{m} = 2;\n{ind}    tmp = {access(rng)};\n{ind}}}")
        elif r < .9:
            lines.append(f"{ind}clear(&D);")
        else:
            lines.append(f"{ind}tmp = {access(rng)} + {access(rng)};")
    pre = rng.choice(["", "", "typedef struct { char pad[60]; s32 f; } __repair_rec_60_s32;\n", "int g;\n"])
    body = "\n".join(lines)
    return [f"{pre}void f(char **p, char *q, s32 v) {{\n{ind}struct {{ {decl} }} locals;\n{ind}s32 x, tmp;\n{body}\n}}\n", rng.choice(["f"] * 19 + ["g"])]


FUNCTIONS = {"frame_write_alias_split.variants": args}
