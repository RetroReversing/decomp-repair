"""Generators for shared_result_scratch (tests/module_diff.py): successive guarded pointer results, with random mutations."""

TYPES = ["Obj *", "Obj *", "struct Node *", "Obj*", "u8 *"]


def block(rng, var, call, others):
    guard = rng.choice([f"if ({var} != NULL) {{", f"if ({var} != 0) {{", f"if ({var}) {{"] * 6 + [f"if ({var} == NULL) {{"])
    between = rng.choice(["", "", "", "", "", "", "", "", f"\n    x = {var};", "\n    y = 1;", "\n    y = 1;\n    z = 2;", "\n    a = 1; b = 2; c = 3; d = 4;"])
    inner = rng.choice([f"{var}->kind = 1;", f"{var}->prev = {others};", f"x = {var}->a + {var};", f"{var}->kind = 1;"] * 5 + [f"{var} = 0;", f"use(&{var});", f"{var}++;"])
    return f"    {var} = {call}();{between}\n    {guard}\n        {inner}\n    }}\n"


def args(rng):
    n = rng.choice([1, 2, 2, 3, 4])
    names = ["first", "second", "third", "fourth"][:n]
    decls = ""
    for v in names:
        ty = TYPES[0] if rng.random() < .9 else rng.choice(TYPES)
        if rng.random() < .93:
            decls += f"    {ty}{v};\n" if ty.endswith("*") and rng.random() < .3 else f"    {ty} {v};\n"
    body = "".join(block(rng, v, rng.choice(["make", "make", "alloc"]), names[0]) for v in names)
    tail = rng.choice(["", "", "    return first;\n", "    use(second);\n"])
    pre = rng.choice(["", "", "#define X 1\n"])
    src = f"{pre}void f(void) {{\n{decls}{body}{tail}}}\n"
    if rng.random() < .05:
        src = src.replace("{\n    Obj", "{\n    int shared_result;\n    Obj", 1)
    return [src, rng.choice(["f"] * 14 + ["g"])]


FUNCTIONS = {"shared_result_scratch.variants": args}
