"""Generators for sentinel_countdown_postdec: m2c's `n = E - 1; if (n != -1) { for (;;) { n -= 1; BODY; if (n == -1) { exit } } }`."""

def args(rng):
    n = rng.choice(["n", "n", "count"])
    typ = rng.choice(["u32", "s32", "unsigned int", "int", "u32", "unsigned", "long", "u16"])
    value = rng.choice(["a", "a->len", "(a + b)", "x * 2", "arr[i]", "a", "a", "a * 3", "a + b", "a->len", "a ? b : c", "a & 3"])
    neg = rng.choice(["-1", "-1", "(-1)", "0xFFFFFFFF", "0xFFFFFFFFU", "-0x1", "-1", "-1"] + ["-2"] * (rng.random() < .1))
    step = rng.choice([f"{n} -= 1;", f"{n}--;", f"--{n};", f"{n} = {n} - 1;", f"{n} -= 1;", f"{n} -= 1;", f"{n} -= 2;"])
    body = rng.choice(["        *p++ = 0;", "        foo(i);", "        *p++ = 0;", "        foo(i);", "        x += 3;", "        if (x) break;", f"        use({n});", "        continue;", "        goto top;"])
    kind = rng.choice(["for", "for", "do"])
    exitk = rng.choice(["break;", "goto done;", "goto done;", "return 0;", "return;"])
    label = rng.choice(["done", "done"])
    tail_after = rng.choice([f"{label}:\n", f"{label}:\n    ;\n", f"{label}:\n    return 0;\n", f"{label}:\n    return 0;\n", "    return 0;\n", ""])
    if kind == "for":
        loop = f"for (;;) {{\n        {step}\n{body}\n        if ({n} == {neg}) {{ {exitk} }}\n    }}"
    else:
        loop = f"do {{\n        {step}\n{body}\n    }} while ({n} != {neg});"
    guard = rng.choice([f"if ({n} != {neg}) {{\n    {loop}\n    }}"] * 6 + [f"if ({n} != {neg}) {{\n    {loop}\n    }} else {{ x = 1; }}"])
    pre = rng.choice(["", "", "", "y = 1;\n    ", f"{n} = 0;\n    "])
    decl = rng.choice([f"{typ} {n};"] * 8 + [f"{typ} {n}, q;", f"{typ} *{n};"])
    mid = rng.choice(["", "", "", "", "    foo();\n", "    if (z) {\n", "    top:\n"])
    src = f"s32 f(s32 a) {{\n    {decl}\n    {pre}{n} = {value} - {rng.choice(['1', '1', '0x1', '2'])};\n{mid}    {guard}\n{tail_after}}}\n"
    return [src, rng.choice(["f"] * 19 + ["g"])]


FUNCTIONS = {"sentinel_countdown_postdec.variants": args}
