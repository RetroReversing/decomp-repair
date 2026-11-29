"""Generators for mirrored_return_value.variants: m2c's `v = ok; ... return v;` mirrors of a result local, over branches, loops and gotos."""

NUMS = ["0", "1", "5", "-1", "0x10", "2u", "010", "0x7fffffffffffffffffffffffffffffff"]


def src(rng):
    num = rng.choice(NUMS[:6] if rng.random() < .9 else NUMS)
    names = rng.choice([("ok", "v"), ("res", "v0"), ("w", "v")])
    w, v = names
    extra = rng.random() < .3
    decl = f"    s32 {w};\n    s32 {v};\n" + ("    s32 other;\n" if extra else "")
    if rng.random() < .1:
        decl = decl.replace(f"s32 {v}", f"u8 {v}")
    body = [f"{w} = {rng.choice(NUMS[:6])};", f"{v} = {num};"] if rng.random() < .8 else [f"{w} = {num};"]
    for _ in range(rng.randint(1, 4)):
        r = rng.random()
        if r < .3:
            body.append(f"if (find() == {rng.randint(0, 6)}) {{\n        {w} = {rng.choice(NUMS[:4])};\n        {v} = {w};\n    }}")
        elif r < .45:
            body.append(f"if (n > {rng.randint(0, 3)}) {{\n        {v} = {rng.choice(NUMS[:4])};\n    }}")
        elif r < .55:
            body.append(f"{v} = {w};")
        elif r < .65:
            body.append(f"while (n--) {{\n        {w} = {rng.choice(NUMS[:4])};\n        {v} = {w};\n    }}")
        elif r < .72:
            body.append(rng.choice([f"{w}++;", f"{w} += 2;", f"use(&{w});", f"{v}++;", f"{w} = n;", f"{v} = other;"]))
        elif r < .8:
            body.append(rng.choice([f"if (n) return {v};", "goto end;", "end:", f"if (n == 2) {{\n        return {w};\n    }}"]))
        elif r < .9:
            body.append(f"if (n) {v} = {w};")
        else:
            body.append(f"use({v});")
    body.append(f"return {v};")
    return f"s32 f(s32 n) {{\n{decl}" + "".join(f"    {b}\n" for b in body) + "}\n"


def args(rng):
    return [src(rng), rng.choice(["f"] * 24 + ["nope"])]


FUNCTIONS = {"mirrored_return_value.variants": args}
