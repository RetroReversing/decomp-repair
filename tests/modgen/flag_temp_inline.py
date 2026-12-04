"""Generators for flag_temp_inline.variants: m2c-style `v = flags & K;` temporaries assigned in several places, read as `v != 0`, with the flag word
assigned once (or more, to reach the control-flow proof), around branches and gotos."""

MASKS = ["4", "8", "0x10", "1", "0xFF", "2"]


def src(rng):
    word = rng.choice(["flags", "hit", "bits"])
    temps = rng.sample(["fast", "slow", "var_v0", "mode"], rng.randint(1, 3))
    masks = {t: rng.choice(MASKS) for t in temps}
    names = temps + ["hit2"]
    decl = f"    u32 {word};\n" if rng.random() < .6 else ""
    decl += "".join(f"    s32 {t};\n" for t in names)
    body = []
    body.append(rng.choice([f"{word} = *(u8 *)p;", f"{word} = n;", f"{word} = 0;", f"{word} = n + 1;"]) if decl.startswith("    u32") else "")
    for t in temps:
        body.append(f"{t} = {word} & {masks[t]};")
    for _ in range(rng.randint(1, 4)):
        r = rng.random()
        t = rng.choice(temps)
        if r < .3:
            m = masks[t] if rng.random() < .93 else rng.choice(MASKS)
            body.append(f"if (n > {rng.randint(0, 3)}) {{\n        {t} = {word} & {m};\n        hit2 = 1;\n    }}")
        elif r < .45:
            body.append(f"if ({t} != 0) {{\n        use(hit2);\n    }}")
        elif r < .6:
            body.append(f"if (({t} != 0) && (n == 3)) {{\n        use({t});\n    }}")
        elif r < .7:
            body.append(rng.choice([f"{word} = 0;", f"{word}++;", f"{word} |= 1;", f"{word} = n;"]))
        elif r < .8:
            body.append(f"use({t});")
        elif r < .87:
            body.append(rng.choice(["goto done;", "done:", "while (n) { n--; }", "if (n) {\n        goto done;\n    }"]))
        elif r < .93:
            body.append(f"{t} = {word} & {masks[t]};")
        else:
            body.append(rng.choice([f"use(&{t});", f"{t} = n;", f"hit2 = {t} & 1;", f"{t}++;"]))
    if rng.random() < .15:
        body.insert(rng.randint(0, len(body)), "volatile_marker();")
    pre = ""
    if not decl.startswith("    u32"):
        pre = "" 
    params = rng.choice(["void *p, s32 n", f"void *p, s32 n", f"u32 {word}, s32 n"]) if decl.startswith("    u32") is False else "void *p, s32 n"
    if not decl.startswith("    u32"):
        params = f"u32 {word}, s32 n"
    text = f"void f({params}) {{\n{decl}\n" + "".join(f"    {b}\n" for b in body if b) + "}\n"
    if rng.random() < .04:
        text = text.replace("    s32 hit2;", "    volatile s32 hit2;")
    if rng.random() < .8:
        text = text.rstrip("\n")
    return text


def args(rng):
    return [src(rng), rng.choice(["f"] * 24 + ["nope"])]


FUNCTIONS = {"flag_temp_inline.variants": args}
