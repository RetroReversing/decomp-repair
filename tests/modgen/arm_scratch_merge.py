"""Generators for arm_scratch_merge: narrow scratch locals copied into a function-wide local, and a scratch reused in several arms."""


def merge_fn(rng):
    tb = rng.choice(["u8", "s8", "u16", "s16", "s32", "u8"])
    ta = rng.choice(["s32", "int", "signed int", "u8", "s16"])
    d = [f"    {tb} temp_s4;", f"    {ta} var_s4;", "    s32 other;"]
    rng.shuffle(d)
    body = []
    if rng.random() < .8:
        body.append("    temp_s4 = (x & 0x3F) & 0xFF;")
    if rng.random() < .5:
        body.append("    other = temp_s4 + 1;")
    if rng.random() < .15:
        body.append("lbl:")
    if rng.random() < .1:
        body.append("    p = &temp_s4;")
    copy = rng.choice(["    var_s4 = temp_s4;", "    var_s4 = temp_s4 & 0xF;", "    var_s4 = other;", "    var_s4 = temp_s4 + other;", "    x = 3;"])
    if rng.random() < .5:
        arm = f"    if (x) {{\n    temp_s4 = 3;\n    other = temp_s4;\n{copy}\n    }}"
        body.append(arm)
    else:
        body.append(copy)
    if rng.random() < .3:
        body.append("    return var_s4;")
    return "s32 f(s32 x) {\n" + "\n".join(d) + "\n" + "\n".join(body) + "\n}\n"


def split_fn(rng):
    d = [f"    {rng.choice(['s32', 'u8', 'int'])} lo5;", "    s32 var_s4;"]
    head = rng.choice(["    lo5 = 1;", "    lo5 = x;", "    x = lo5;"])
    arms = []
    for i in range(rng.randint(1, 4)):
        use = rng.choice([f"    lo5 = x + {i};\n    var_s4 = lo5;", f"    lo5 = {i};\n    D_{i} = lo5;\n    y = lo5;", f"    D_{i} = lo5;\n    lo5 = 2;"])
        arms.append(f"    if (x == {i}) {{\n{use}\n    }}")
    tail = rng.choice(["", "    return var_s4;", "    D_9 = lo5;"])
    gt = rng.choice(["", "", "", "    goto back;\n", "back:\n"])
    return "s32 f(s32 x) {\n" + "\n".join(d) + "\n" + gt + head + "\n" + "\n".join(arms) + "\n" + tail + "\n}\n"


def args(rng):
    src = merge_fn(rng) if rng.random() < .5 else split_fn(rng)
    if rng.random() < .08:
        src = "class A;\n" + src
    return [src, "f" if rng.random() < .95 else "g"]


FUNCTIONS = {"arm_scratch_merge.variants": args}
