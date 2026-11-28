"""Generators for guarded_retry_loop: m2c's `if (t == 0) { n = 1; loop: if (n != 4) {...goto loop;} fallback(); return; } out:`."""


def loop(rng, idx):
    first = rng.choice(["flags[i]", "*(u8 *)(base + (i & 0xFF))", "p->x"])
    second = rng.choice([first, first, first, "flags[i]", "*(u8 *)(i + base)" if "base" in first else first, "other"])
    if rng.random() < .3:
        second = second.replace("(i & 0xFF)", "i")
    n = rng.choice(["n", "n", "cnt"])
    lp = f"loop_{idx}"
    out = f"block_{idx}"
    back = lp if rng.random() > .08 else "elsewhere"
    step = rng.choice([f"{n} += 1;", f"{n}++;", f"{n} += 1;"] + ([f"{n} += 2;"] if rng.random() < .1 else []))
    ind = rng.choice(["    ", "", "\t"])
    limit = rng.choice(["4", "LIMIT", "8"])
    ending = rng.choice(["fallback();\n        return;", "return 0;", "fallback();", "g();\n        return;"])
    extra = rng.choice(["", f"\n            i = (i + 1) & 3;", f"\n            j = j + 1;"])
    text = (f"{ind}if ({first} == 0) {{\n        {n} = 1;\n    {lp}:\n        if ({n} != {limit}) {{{extra}\n            {step}\n"
            f"            if ({second} != 0) {{\n                goto {out};\n            }}\n            goto {back};\n        }}\n"
            f"        {ending}\n    }}\n    {out}:")
    if rng.random() < .15:
        text += ";"
    if rng.random() < .15:
        text += f"\n    if (c) goto {out};"
    if rng.random() < .1:
        text += f"\n    use({n});"
    return text


def source(rng):
    parts = [loop(rng, i + 1) for i in range(rng.choice([1, 1, 1, 2, 5]))]
    return "int f(int c) {\n" + "\n    work();\n".join(parts) + "\n    return 1;\n}\n"


def args(rng):
    return [source(rng), rng.choice(["f"] * 9 + ["z"])]


FUNCTIONS = {"guarded_retry_loop.variants": args}
