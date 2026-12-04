"""Generators for return_carrier_merge.variants: m2c's `var_v0 = var_a0;` copies into the returned local, with guarded comma copies, labels,
in-place updates, mixed types and the branch shapes that make members interfere."""


def src(rng):
    names = rng.sample(["var_v0", "var_a0", "temp", "var_a1", "res"], rng.randint(2, 3))
    carrier, others = names[0], names[1:]
    types = ["s32"] * 6 + ["u8", "int"]
    decls = "".join(f"    {rng.choice(types) if rng.random() < .1 else 's32'} {n};\n" for n in names)
    body = [f"{others[0]} = f();"]
    for _ in range(rng.randint(1, 4)):
        r = rng.random()
        o = rng.choice(others)
        if r < .25:
            body.append(f"if ({others[0]} == {rng.randint(0, 5)}) {{\n        {o} = {rng.randint(1, 9)};\n        goto block_9;\n    }}")
        elif r < .4:
            body.append(f"if (({others[0]} == 4) || ({carrier} = {others[0]}, ({others[0]} == 0xA))) {{\n        {o} = 2;\n    block_9:\n        {carrier} = {o};\n    }}")
        elif r < .55:
            body.append(f"if (n > {rng.randint(0, 3)}) {{\n        {carrier} = {o};\n    }}")
        elif r < .65:
            body.append(f"{carrier} = {o};")
        elif r < .72:
            body.append(rng.choice([f"{carrier}++;", f"{o} += 1;", f"{carrier} = {rng.randint(0, 9)};", f"{o} = {carrier};", f"use({o});", f"use({carrier});"]))
        elif r < .8:
            body.append(f"while (n--) {{\n        {o} = n;\n        {carrier} = {o};\n    }}")
        elif r < .88:
            body.append(f"if ({others[0]} == 3) {{\n        {carrier} = {o};\n    }} else {{\n        {carrier} = {others[0]};\n    }}")
        else:
            body.append(rng.choice(["goto block_9;", "block_9:", f"{carrier} = {others[0]};"]))
    ret = carrier if rng.random() < .85 else rng.choice(others)
    return f"s32 f(s32 n) {{\n{decls}" + "".join(f"    {b}\n" for b in body) + f"    return {ret};\n}}\n"


def args(rng):
    return [src(rng), rng.choice(["f"] * 24 + ["nope"])]


FUNCTIONS = {"return_carrier_merge.variants": args}
