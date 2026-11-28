"""Generators for masked_copy_inline (tests/module_diff.py): word locals that copy a u8/u16 variable masked to its width."""


def args(rng):
    kind = rng.choice(["u16", "u16", "u8"])
    mask = {"u16": ["0xFFFF", "0xffff", "65535", "0xFFFFU", "0xFF"], "u8": ["0xFF", "0xff", "255", "0xFFU", "0xFFFF"]}[kind]
    word = rng.choice(["s32", "s32", "u32", "int", "unsigned int", "long", "s16"])
    var = rng.choice(["var_a1", "x"])
    param = rng.random() < .35
    copies = [f"c{i}" for i in range(rng.randint(1, 3))]
    decl = [f"    {word} {c};" for c in copies if rng.random() < .9]
    if not param:
        decl.append(f"    {kind} {var};")
    body = []
    for c in copies:
        body.append(f"    {c} = {var} & {rng.choice(mask)};")
    body.append("loop:")
    for _ in range(rng.randint(1, 4)):
        c = rng.choice(copies)
        k = rng.random()
        if k < .4:
            body.append(f"    if (t[{c}].m1 == 2) {{ {var} = t[{c}].m10; }}")
        elif k < .55:
            body.append(f"    {var} = t[{c}].m10;")
        elif k < .65:
            body.append(f"    {c} = {var} & {rng.choice(mask)};")
        elif k < .75:
            body.append(f"    {var}++;")
        elif k < .8:
            body.append(f"    p = &{c};")
        elif k < .85:
            body.append(f"    {c} += 1;")
        elif k < .9:
            body.append(f"    {var} = f({c});")
        else:
            body.append(f"    if ({c} >= limit) goto loop;")
    params = f"{word if rng.random() < .85 else 's8'} {var}" if param else "void"
    if not param and rng.random() < .3:
        params = f"{kind} {var}"
        decl = decl[:-1]
    src = f"void f({params}) {{\n" + "\n".join(decl) + "\n" + "\n".join(body) + "\n}\n"
    return [src, "f" if rng.random() < .95 else "zz"]


FUNCTIONS = {"masked_copy_inline.variants": args}
