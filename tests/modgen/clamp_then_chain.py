"""Generators for clamp_then_chain (tests/module_diff.py): clamps `if (v >= K) x = C; else x = v;` and the copy form."""


def cond(rng, v):
    return rng.choice([f"{v} >= 0x10", f"{v} > 3", f"K <= {v}", f"{v}", "a < b", f"({v} & 1)", f"{v} == 2"])


def arm(rng, text):
    return rng.choice([f"{text};", f"{{ {text}; }}", f"{{\n        {text};\n    }}"]) if rng.random() < .9 else "{ a = 1; b = 2; }"


def site(rng):
    v = rng.choice(["v", "len", "n"])
    x = rng.choice(["x", "out", "r"])
    const = rng.choice(["0x10", "7", "100u", "0", "k", "1L"])
    c = cond(rng, v)
    k = rng.random()
    if k < .45:
        return f"if ({c}) {arm(rng, f'{x} = {const}')} else {arm(rng, f'{x} = {v}')}"
    if k < .6:
        return f"if ({c}) {arm(rng, f'{x} = {const}')} else {arm(rng, f'{rng.choice([x, x, "y"])} = {rng.choice([v, v, "q", "v + 1"])}')}"
    if k < .9:
        return f"{x} = {v}; if ({c}) {arm(rng, f'{x} = {const}')}"
    return f"{x} = {v}; if ({c}) {arm(rng, f'{x} = {const}')} else y = 0;"


def args(rng):
    name = rng.choice(["f"] * 19 + ["g"])
    sites = [site(rng) for _ in range(rng.randint(1, 3))]
    after = rng.choice(["", "", "    return x;\n", "    use(v);\n", "    v = 3;\n", "    y = v;\n", "    v++;\n", "    p->v = 1;\n"])
    body = "\n    ".join(sites)
    src = f"{rng.choice(['', '', '#define A 1\\n'])}int {name}(int v, int len, int n) {{\n    {body}\n{after}}}\n"
    return [src, rng.choice([name] * 19 + ["h"])]


FUNCTIONS = {"clamp_then_chain.variants": args}
