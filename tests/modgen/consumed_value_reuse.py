"""Generators for consumed_value_reuse (tests/module_diff.py): blocks `if (len > c) { s = c / len; v->x = s * v->x; }` in the test's shape."""

TYPES = ["f32", "float", "s32", "int", "u8", "double"]


def block(rng, a, b, v):
    k = rng.random()
    lead = rng.choice(["    ", "\t", ""])
    ext = rng.choice(["", "", "", f"        {a} = 1;\n", f"        {b} = {a} + 1;\n"])
    uses = rng.choice([f"{v}->x = {b} * {v}->x;", f"{v}->x = {b} * {a};", f"{v}->x = {b}->y;", f"x = {b};"])
    head = rng.choice(["if ({a} > 9.0f)", "while ({a} > 9)", "if ({a})", "for (;;)", "{{"])
    head = head.format(a=a)
    val = rng.choice([f"9.0f / {a}", f"{a} + {b}", f"{a} * 2", "3", f"{b}", f"foo({a})", f"{a} == 1"])
    return f"{lead}{a} = root({v}->x);\n{lead}{head} {{\n{lead}    {b} = {val};\n{lead}    {uses}\n{ext}{lead}}}\n" if k < .9 else f"{lead}{b} = {val};\n"


def args(rng):
    t = rng.choice(TYPES[:2] if rng.random() < .8 else TYPES)
    t2 = t if rng.random() < .9 else rng.choice(TYPES)
    names = rng.choice([("len", "s"), ("a", "b"), ("x", "y")])
    decl = f"    {t} {names[0]};\n    {t2} {names[1]};\n" if rng.random() < .9 else f"    {t} {names[0]}, {names[1]};\n"
    if rng.random() < .1:
        decl += "    volatile int q;\n"
    body = "".join(block(rng, names[0], names[1], rng.choice(["a", "b", "p"])) for _ in range(rng.randint(1, 3)))
    if rng.random() < .1:
        body += f"    g(&{names[1]});\n"
    name = rng.choice(["clamp"] * 9 + ["Foo::bar"])
    src = f"float root(float);\nvoid {name}(V *a, V *b, V *p) {{\n{decl}\n{body}}}\n"
    return [src, name if rng.random() < .95 else "other"]


FUNCTIONS = {"consumed_value_reuse.variants": args}
