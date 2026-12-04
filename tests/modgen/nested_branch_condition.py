"""Generators for nested_branch_condition (tests/module_diff.py): `if (v > 0) { if (v < E) body } else { if (-v < E) body }` and m2c's goto form."""

TESTS = ["g > 0.0f", "g >= 0", "0.0f < g", "0 <= g", "!(g > 0.0f)", "g > 1", "x == y", "g > 0 && h", "foo(g) > 0", "(g > 0.0f)", "!g"]
THENS = ["g < 0.00001f", "g <= 0.00001f", "(g < 3)", "g < 1.5", "g < x + 1", "h < 3"]
OTHERS = ["-g < 0.00001f", "(-g) < 0.00001f", "(- g) <= 0.00001f", "-g < 3", "g > 2", "-g < 1.5", "g < x + 1", "-h < 3"]
BODIES = ["g = 0.0f;", "g = 0.0f;", "g = 1.0f;", "x = 1; y = 2;", "return 1;", "L: g = 0.0f;"]


def inner(rng, cond, body, goto=None):
    k = rng.random()
    lead = rng.choice(["        ", "\t\t", "    "])
    if goto:
        return f"{lead}if ({cond}) {{\n{lead}    goto {goto};\n{lead}}}\n" if k < .7 else f"{lead}if ({cond}) goto {goto};\n"
    return f"{lead}if ({cond}) {{\n{lead}    {body}\n{lead}}}\n" + (f"{lead}else x = 2;\n" if k > .93 else "")


def clamp(rng):
    test = rng.choice(TESTS)
    then, other = rng.choice(THENS), rng.choice(OTHERS)
    if rng.random() < .5:
        other = {"g < 0.00001f": "-g < 0.00001f", "g <= 0.00001f": "-g <= 0.00001f", "(g < 3)": "(-g < 3)", "g < 1.5": "-g < 1.5"}.get(then, other)
    body = rng.choice(BODIES[:4])
    k = rng.random()
    if k < .55:
        a, b = inner(rng, then, body), inner(rng, other, body if rng.random() < .85 else body + " ")
        wrap = rng.random()
        if wrap < .15:
            a = f"    {a.strip()}\n"
        return f"    if ({test}) {{\n{a}    }} else {{\n{b}    }}\n"
    if k < .8:
        label = rng.choice(["block_6", "L"])
        return (f"    if ({test}) {{\n{inner(rng, other, '', label)}    }}\n    else if ({then}) {{\n        {label}:\n        {body}\n    }}\n")
    if k < .9:
        return f"    if ({test}) {{\n{inner(rng, then, body)}    }} else {inner(rng, other, body).strip()}\n"
    return f"    if ({test}) {{\n        {body}\n    }}\n"


def args(rng):
    name = rng.choice(["clamp"] * 9 + ["Foo::bar"])
    body = "".join(clamp(rng) for _ in range(rng.randint(1, 3)))
    src = f"f32 {name}(f32 g, f32 h)\n{{\n{body}    return g + h;\n}}\n"
    return [src, name if rng.random() < .95 else "other"]


FUNCTIONS = {"nested_branch_condition.variants": args}
