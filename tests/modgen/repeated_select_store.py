"""Generators for repeated_select_store (tests/module_diff.py): the jump-threaded repeated test (`t = A; if (c) { ...; t = A; if (c) { t = B; } } *p = t;`),
fenced in `do { } while (0)` or not, and the labelled form in a void function's outer else; with near misses."""

COND = ["obj->mode == 1", "M2C_FIELD(obj, s32 *, 4) == 1", "check(obj) == 1", "x", "obj->mode == 2", "a < b"]
VALUES = ["-5", "5", "0x10", "A_", "obj->v", "f(1)", "1.5f", "-0x3A98", "u"]


def fence(rng, text):
    return f"do {{ {text} }} while (0);" if rng.random() < .5 else text


def structured(rng, name):
    c = rng.choice(COND)
    a, b = rng.choice(VALUES[:3]), rng.choice(VALUES)
    again = a if rng.random() < .8 else rng.choice(VALUES)
    inner = rng.choice(["    spawn(obj);\n", "    if (obj->kind == 0xFFFF) {\n        return;\n    }\n    spawn(obj);\n", "    goto L;\n", ""])
    sel = rng.choice([f"{again and 't = ' + again + ';'}\n        if ({c}) {{\n            t = {b};\n        }}", f"if ({c}) {{\n            t = {b};\n        }} else {{\n            t = {a};\n        }}",
                      f"if ({c}) {{\n            t = {b};\n        }}"])
    guard = f"if ({c}) {{\n{inner}        {sel}\n    }}"
    if rng.random() < .5:
        guard = f"do {{ {guard} }} while (0);"
    target = rng.choice(["obj->step", "*p", "M2C_FIELD(obj, s32 *, 0xC)", "g1", "t2"])
    store = rng.choice([f"{target} = t;", f"{target} = t;", f"{target} = t + 1;", f"{target} = u;"])
    if rng.random() < .4:
        store = f"do {{ {store} }} while (0);"
    more = rng.choice(["    move(obj);\n", "", "    t = 2;\n", "    use(&t);\n"])
    return (f"void {name}(Obj *obj, s32 *p) {{\n    s32 t;\n    s32 u;\n    s32 t2;\n\n    t = {a};\n    {guard}\n    {store}\n{more}}}\n")


def labelled(rng, name):
    c = rng.choice(COND[:2])
    d = rng.choice(["kind != 0", "kind == 3", "x"])
    a, b = rng.choice(VALUES[:3]), rng.choice(VALUES[:3])
    again = a if rng.random() < .85 else "7"
    after = rng.choice(["        move(obj);\n", "", "        move(obj);\n        t = 2;\n", "        s32 z;\n        move(obj);\n"])
    pre = rng.choice(["        kind = M2C_FIELD(obj, s32 *, 8);\n", "", "        a = 1;\n        kind = 2;\n"])
    return (f"void {name}(void *obj) {{\n    s32 t;\n    s32 kind;\n    s32 a;\n\n    t = {a};\n    if ({c}) {{\n{pre}        if ({d}) {{\n            spawn(obj);\n"
            f"            t = {again};\n            if ({c}) {{\n                t = {b};\n            }}\n            goto block_3;\n        }}\n    }} else {{\nblock_3:\n"
            f"        M2C_FIELD(obj, s32 *, 0xC) = t;\n{after}    }}\n}}\n")


def args(rng):
    name = rng.choice(["tick", "tick", "f"])
    src = labelled(rng, name) if rng.random() < .4 else structured(rng, name)
    return [src, name if rng.random() < .95 else "nope"]


FUNCTIONS = {"repeated_select_store.variants": args}
