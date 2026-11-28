"""Generators for frame_slot_alias_split (tests/module_diff.py): an anonymous frame struct read as members, stores through `(char *)` casts."""


def args(rng):
    ind = "    "
    members = rng.sample([("s32", "sp40"), ("s16", "sp44"), ("u8", "sp46"), ("f32", "sp48"), ("s32", "sp4c[2]"), ("char", "pad[3]"),
                          ("u16", "sp58"), ("unsigned int", "sp5c")], rng.randint(1, 5))
    decl = " ".join(f"{t} {n};" for t, n in members)
    if rng.random() < .05:
        decl += " struct inner z;"
    if rng.random() < .01:
        decl = decl.replace("sp4c[2]", "sp4c[ 02 ]")
    names = [n.split("[")[0] for _, n in members] + ["nope"]
    lines = []
    for _ in range(rng.randint(1, 6)):
        r = rng.random()
        m = rng.choice(names)
        if r < .35:
            lines.append(f"{ind}x = locals.{m};")
        elif r < .38:
            lines.append(f"{ind}locals.{m} = 3;")
        elif r < .4:
            lines.append(f"{ind}locals.{m}++;")
        elif r < .42:
            lines.append(f"{ind}++locals.{m};")
        elif r < .45:
            lines.append(f"{ind}y = &locals.{m};")
        else:
            ty = rng.choice(["s32", "s16", "u16", "s32", "unsigned int", "s32", "u16", "u8", "foo_t"])
            off = rng.choice(["0x34", "0x36", "8", "0x38", "52", "0x40", "0x35"] + ["010"] * (rng.random() < .03))
            ptr = rng.choice(["p", "q", "p", "q", "locals"])
            op = rng.choice(["=", "=", " |= ", "+=", "=="])
            lines.append(f"{ind}*(({ty} *) (((char *) {ptr}) + {off})){op}v;")
    body = "\n".join(lines)
    pre = "typedef struct { char pad[52]; s32 f; } __repair_rec_52_s32;\n" if rng.random() < .3 else ""
    return [f"{pre}void f(char *p, char *q, s32 v) {{\n{ind}struct {{ {decl} }} locals;\n{ind}s32 x;\n{body}\n}}\n", rng.choice(["f"] * 9 + ["g"])]


FUNCTIONS = {"frame_slot_alias_split.variants": args}
