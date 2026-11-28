"""Generators for clamp_zero_idiom (tests/module_diff.py): m2c's `x & ((s32) ~x >> 0x1F)` as a copy and its mask or in place."""


def site(rng, k):
    ty = rng.choice(["s32", "s32", "u32", "int", "s16", "unsigned int", "u8"])
    a, r = f"temp_a{k}", f"temp_t{k}"
    shift = rng.choice(["(s32) ~{x} >> 0x1F", "(int) ~{x} >> 31", "s32 ~{x} >> 0x1f", "(s32) ~ {x}  >>  0x1F"])
    form = rng.random()
    if form < .6:
        decl = [f"    s32 {a};", f"    {ty} {r};"]
        body = [f"    {a} = arg{k} - 1;", f"    {r} = {a} & (" + shift.format(x=a) + ");"]
        if rng.random() < .15:
            body.append(f"    other = {a};")
    elif form < .9:
        decl = [f"    {ty} {r};"]
        body = [f"    {r} = {r} & (" + shift.format(x=r) + ");"]
    else:
        decl = [f"    {ty} {r};"]
        body = [f"    {r} = arg{k} & (" + shift.format(x="arg" + str(k)) + ");"]
    return decl, body


def args(rng):
    n = rng.randint(1, 3)
    decls, body = [], []
    for k in range(1, n + 1):
        d, b = site(rng, k)
        decls += d
        body += b
    if rng.random() < .1:
        decls = [d for d in decls if rng.random() < .8]
    if rng.random() < .1:
        body.insert(rng.randint(0, len(body)), "    if (x) {")
        body.append("    }")
    src = "void f(u32 arg0, u32 arg1, u32 arg2, u32 arg3) {\n" + "\n".join(decls) + "\n    u32 other;\n\n" + "\n".join(body) + "\n    other = temp_t1 + 1;\n}\n"
    if rng.random() < .1:
        src = src.replace("register", "")
    return [src, rng.choice(["f"] * 14 + ["zz"]), ""]


FUNCTIONS = {"clamp_zero_idiom.variants": args}
