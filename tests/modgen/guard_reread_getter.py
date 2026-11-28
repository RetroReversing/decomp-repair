"""Generators for guard_reread_getter (tests/module_diff.py): a guarded field read, copied to a local and guarded again."""


def source(rng):
    read = rng.choice(["obj->type", "obj->type", "obj->a.b", "M2C_FIELD(obj, u8 *, 0x10)", "((T *) obj)->type", "*(u16 *) ((char *) obj + 0x1C)", "other->type"])
    const = rng.choice(["NONE", "0", "-1", "NULL", "0x10", "5U"])
    local = rng.choice(["type", "t", "kind"])
    ldecl = rng.choice([f"    s32 {local};\n"] * 5 + [f"    u8 {local};\n", f"    f32 {local};\n", f"    unsigned int {local};\n", ""])
    ptr = rng.choice(["T *obj", "struct S *obj", "const T *obj", "void *obj", "int x"])
    copyread = read if rng.random() > .12 else "obj->other"
    again = rng.choice([f"if ({local} != {const})", f"if ({local} == {const})", f"if ({local} < {const})"] * 1 + [f"if ({local} != {const})"] * 4)
    pre = rng.choice(["", "", "", "volatile int vv;\n"])
    head = rng.choice([f"s32 f({ptr}, s32 n)", f"s32 f({ptr})", f"static s32 f({ptr}, T *other)"])
    body = (ldecl + pre + f"    if ({read} != {const}) {{\n        {local} = {copyread};\n        r = table[{local}] * obj->scale;\n"
            f"        {again} {{\n            g({local});\n        }}\n    }}\n")
    if rng.random() < .2:
        body += body.split("    if (")[1].join(["    if (", ""]) if False else ""
    return head + " {\n" + body + "}" + rng.choice(["", "\n"])


def variants(rng):
    return [source(rng), rng.choice(["f"] * 9 + ["g"])]


FUNCTIONS = {"guard_reread_getter.variants": variants}
