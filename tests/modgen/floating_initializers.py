"""Generators for floating_initializers: float locals loaded from `ptr->field`, single and grouped, with qualifiers and decoys."""


def args(rng):
    ty = rng.choice(["float"] * 6 + ["f32", "double"])
    fields = rng.sample(["x", "y", "z", "w", "u"], 4)
    ptrs = rng.sample(["a", "b", "v", "w"], 2)
    kind = rng.random()
    names = rng.sample(["ax", "bx", "ay", "by", "az", "bz", "t", "s"], 6)
    body = []
    if kind < .4:
        for i in range(rng.randint(2, 5)):
            p, f = rng.choice(ptrs), rng.choice(fields)
            body.append(rng.choice(["    {t} {n} = {p}->{f};", "    {t} {n} = {p}->{f};", "    {t} {n};\n    {n} = {p}->{f};", "    {t}   {n}  =  {p} -> {f} ;"]).format(t=ty, n=names[i], p=p, f=f))
        if rng.random() < .3:
            body.insert(rng.randint(0, len(body)), "    use(1);")
    elif kind < .7:
        for _ in range(rng.randint(1, 3)):
            n = rng.randint(2, 4)
            items = ", ".join(f"{names[i]} = {rng.choice(ptrs)}->{rng.choice(fields)}" for i in range(n))
            body.append(f"    {ty} {items};")
    else:
        n = rng.randint(2, 4)
        decl = ", ".join(f"{names[i]} = {rng.choice(ptrs)}->{rng.choice(fields)}" for i in range(n))
        body.append(f"    {ty} {decl};")
        decl2 = ", ".join(f"{names[i]}2 = {rng.choice(ptrs)}->{rng.choice(fields)}" for i in range(n))
        body.append(f"    {rng.choice([ty, ty, 'double'])} {decl2};")
    if rng.random() < .15:
        body.insert(1, f"    {ty} {names[5]} = q->{fields[0]};")
    if rng.random() < .1:
        body.append(f"    {ptrs[0]}->{fields[0]} = {names[0]};")
    body.append("    return " + " + ".join(names[:2]) + ";")
    params = rng.choice([f"Vec *{ptrs[0]}, Vec *{ptrs[1]}", f"const Vec *{ptrs[0]}, const Vec *{ptrs[1]}", f"struct S *{ptrs[0]}, struct S *{ptrs[1]}", f"Vec *{ptrs[0]}, Q *{ptrs[1]}"])
    pre = rng.choice(["typedef struct { float x, y, z, w, u; } Vec;\n"] * 3 + ["", "typedef volatile float VF;\ntypedef struct { VF x; } Q;\n", "#define M(x) x\n", "typedef struct { float x; } Q;\n"])
    src = pre + f"{ty} f({params}) {{\n" + "\n".join(body) + "\n}\n"
    if rng.random() < .05:
        src = src.replace("{\n", "{\n    asm(\"\");\n", 1)
    header = rng.choice(["", "", "", "typedef volatile float Q;\n", "#define a b\n", "#define __LINE__ 3\n"])
    return [src, "f" if rng.random() < .95 else "g", header]


FUNCTIONS = {"floating_initializers.variants": args}
