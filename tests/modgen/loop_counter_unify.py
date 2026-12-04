"""Generators for loop_counter_unify (tests/module_diff.py): integer counters of mixed widths, each set right before its own loop."""

TYPES = ["s32", "s32", "u32", "int", "long", "u8", "s8", "char", "u16", "s16", "short", "unsigned char", "signed char", "unsigned", "unsigned int", "float", "u8 *"]


def loop(rng, v, i):
    k = rng.random()
    n = rng.choice(["0x40", "10", "0x80", "n", "3"])
    if k < .35:
        return f"    {v} = {rng.choice(['0', '0', '1', '0xF', '-1'])};\n    do {{\n        a[{v}] = {i};\n        {v} += 1;\n    }} while ({v} < {n});\n"
    if k < .6:
        return f"    for ({v} = 0; {v} < {n}; {v}++) {{\n        b[{v}] = {i};\n    }}\n"
    if k < .8:
        return f"    {v} = 0;\n    while ({v} < {n}) {{\n        put({v} & 0xFF);\n        {v}++;\n    }}\n"
    if k < .9:
        return f"    {v} = 0;\n    use(1);\n    do {{\n        put({v});\n        {v} = {v} + 1;\n    }} while ({v} < {n});\n"
    return f"    {v} = 0;\n    do {{\n        put({v});\n    }} while (q());\n"


def args(rng):
    count = rng.choice([2, 3, 3, 4, 5])
    names = [rng.choice(["var_s1", "i", "j", "idx", "key"]) + (f"_{k}" if k else "") for k in range(count)]
    types = [rng.choice(TYPES[:-2] if rng.random() < .9 else TYPES) for _ in names]
    body = "".join(f"    {t} {n};\n" for t, n in zip(types, names))
    if rng.random() < .15:
        body += "    u8 *p;\n"
    for i in range(rng.randint(count, count + 3)):
        v = names[i % count] if rng.random() < .8 else rng.choice(names)
        body += loop(rng, v, i)
        if rng.random() < .1:
            body += rng.choice([f"    use({rng.choice(names)});\n", "    if (n) { g(); }\n", f"    p = &{rng.choice(names)};\n", "    asm(\"nop\");\n"])
    return ["void walk(Entity *e, u8 *a, u8 *b, s32 n) {\n" + body + "}\n", rng.choice(["walk"] * 15 + ["other"])]


FUNCTIONS = {"loop_counter_unify.variants": args}
