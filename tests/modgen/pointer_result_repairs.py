"""Generator for pointer_result_repairs.variants: two same-typed pointer locals each set by an ordinary direct call (`p = make(x);`), used in
disjoint lifetimes (sequential or in sibling blocks), so the second can reuse the first; initializers, other definitions, macros, address-taken
locals and overlapping lifetimes make the negative cases."""


def src(rng):
    t1 = rng.choice(["Obj", "Obj", "struct Obj"])
    t2 = t1 if rng.random() < .85 else "Other"
    lines = [f"{t1} *a;", f"{t2} *b;"]
    if rng.random() < .3:
        lines.append("Obj *c;")
    nested = rng.random() < .4
    call1 = rng.choice(["a = make(x);", "a = make(x);", "a = make(x, 1);", "a = x;", "a = make(x) + 1;"])
    call2 = rng.choice(["b = make(y);", "b = make(y);", "b = y;", "b = make(&y);"])
    use1 = rng.choice(["use(a);", "use(a);", "use(a, b);", "a->v = 1;"])
    use2 = rng.choice(["use(b);", "use(b);", "b->v = 2;", "use(a);", "use(&b);"])
    if rng.random() < .15:
        lines[0] = lines[0].replace(";", " = 0;")
    body = []
    if nested:
        body.append(f"if (x) {{\n        {call1}\n        {use1}\n    }} else {{\n        {call2}\n        {use2}\n    }}")
    else:
        body += [call1, use1, call2, use2]
    if rng.random() < .15:
        body.append(rng.choice(["use(a);", "use(b);", "return;"]))
    if rng.random() < .1:
        body.insert(0, rng.choice(["a = make(1);", "if (y) { b = make(2); }"]))
    s = ("#define use(p) sink(p)\n" if rng.random() < .05 else "") + "void f(int x, int y) {\n" + "".join(f"    {l}\n" for l in lines) + "".join(f"    {b}\n" for b in body) + "}\n"
    return s


def args(rng):
    return [src(rng), rng.choice(["f"] * 30 + ["nope"]), rng.choice(["", "", "typedef struct Obj { int v; } Obj;\n", "#define make mk\n"])]


FUNCTIONS = {"pointer_result_repairs.variants": args}
