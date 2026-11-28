"""Generators for guard_member_copy (tests/module_diff.py): `V = obj->child; obj->timer = -1; if (V != NULL) {` sites."""


def site(rng, v, k):
    base = rng.choice(["obj", "obj", "o2"])
    load = rng.choice([f"{base}->child", f"M2C_FIELD({base}, struct X *, 0x48)", f"*{base}", f"{base}->next", f"foo({base})", f"M2C_FIELD({base}, s32, 8)", f"{v}->x",
                       f"M2C_FIELD({base}, s32, 010)"])
    mids = []
    for _ in range(rng.choice([0, 1, 1, 2])):
        mids.append("    " + rng.choice([f"{base}->timer = -1;", f"M2C_FIELD({base}, s16, 0x4C) = 0;", f"{base}->child = 0;", f"M2C_FIELD({base}, s32, 0x4A) = 1;", "z = 3;", f"{v} = 1;",
                                          f"M2C_FIELD({base}, s32, 0x48) = 0;", f"{base}->w += 1;", "x = g();", f"{base}->_a = 1;", f"{base}->b = 2;"]))
    guard = rng.choice([f"if ({v})", f"if ({v} != 0)", f"if ({v} != NULL)", f"if ({v} == 0)", f"if ({v} != 1)"])
    tail = rng.choice([" {\n        use();\n    }\n", " {\n    use();\n    }\n", " {\n    }\n", " {\n        use();\n    } else {\n        no();\n    }\n", " use();\n"])
    return f"    {v} = {load};\n" + "".join(m + "\n" for m in mids) + f"    {guard}" + tail


def args(rng):
    n = rng.choice([1, 2, 2, 3])
    names = ["a", "b", "c"][:n]
    body = ""
    for v in names:
        body += site(rng, v, 0)
        if rng.random() < .15:
            body += f"    use({v});\n"
        if rng.random() < .1:
            body += f"    p = &{v};\n"
    typ = rng.choice(["struct X *", "struct X *", "struct Y *", "s32 *"])
    decls = "".join(f"    {typ if (i == 0 or rng.random() < .8) else 'struct Y *'}{v};\n" for i, v in enumerate(names))
    arms = ""
    if n >= 2 and rng.random() < .5:
        body = f"    if (flag) {{\n    {names[0]} = obj->child;\n    if ({names[0]}) {{\n        use();\n    }}\n    }} else {{\n    {names[1]} = obj->next;\n    if ({names[1]}) {{\n        use();\n    }}\n    }}\n"
    src = f"void f(struct X *obj, struct X *o2, s32 flag) {{\n{decls}    s32 z;\n    s32 x;\n    s32 *p;\n{body}}}\n"
    return [src, rng.choice(["f"] * 15 + ["nope"])]


FUNCTIONS = {"guard_member_copy.variants": args}
