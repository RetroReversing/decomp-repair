"""Generators for dead_pointer_address_reuse: a pointer local set to `&sym`, dead, then a later loop reading another `&sym2`, with and without the `do { } while (0)` fence."""


def args(rng):
    name = rng.choice(["f"] * 12 + ["g"])
    ty = rng.choice(["Rec", "struct S", "u8", "s32", "const char"])
    own, other, third = rng.choice([("a", "b", "c"), ("D_1", "D_2", "D_3"), ("x", "y", "z")])
    use_before = rng.choice(["use(p->v);", "p->v = 1;", "", "q = *p;"])
    use_after = rng.choice(["", "", "use(p);"])
    loop_kind = rng.choice(["for (i = 0; i < 4; i++)", "while (n--)", "do", "for (;;)"])
    loop_body = rng.choice([f"walk(&{other});", f"walk(&{other}, &{third});", f"walk(&{other}[2]);", f"walk(&{own});", "walk(0);", f"s = &{other}; t = &{third};"])
    loop = f"{loop_kind} {{\n        {loop_body}\n    }}"
    if loop_kind == "do":
        loop += " while (n--);"
    fenced = rng.random() < .5
    inner = f"    {ty} *p = &{own};\n    {use_before}\n    {loop}\n    {use_after}"
    if rng.random() < .3:
        inner = f"    {ty} *p = &{own};\n    {use_before}\n    {{\n        {loop}\n    }}\n    {use_after}"
    if fenced:
        body = f"    int i;\n    do {{\n{inner}\n    }} while (0);\n"
    else:
        body = f"    int i;\n{inner}\n"
    src = f"void {name}(int n) {{\n{body}}}\n"
    return [src, name if rng.random() < .95 else "h"] + ([""] if rng.random() < .3 else [])


FUNCTIONS = {"dead_pointer_address_reuse.variants": args}
