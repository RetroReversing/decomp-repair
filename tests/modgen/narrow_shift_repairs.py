"""Generators for narrow_shift_repairs (tests/module_diff.py): m2c shift pairs for an s16/s8 variable."""


def variants(rng):
    v = rng.choice(["var_v0", "v", "x"])
    ty = rng.choice(["s32", "s32", "u32", "int", "s16"])
    up = rng.choice(["0x10", "16", "0x18", "24"])
    amounts = lambda: up if rng.random() < .93 else rng.choice(["0x10", "16", "0x18", "24"])
    sets = [f"        {v} = {rng.choice(['g(arg0)', '(arg0 - 1)', 'a ; b', ' 1 '])} << {amounts()};" for _ in range(rng.randint(0, 3))]
    if rng.random() < .1:
        sets.append(f"        {v} = {v} >> 16;")
    reads = [f"    temp = {v} >> {amounts()};" for _ in range(rng.randint(0, 2))]
    if rng.random() < .15:
        reads.append(rng.choice([f"    return {v};", f"    q = &{v};", f"    {v} = 2;", f"    w = a.{v};"]))
    decl = rng.choice([f"    {ty} {v};\n"] * 5 + [f"    {ty} {v}, w;\n", f"  {ty}  {v} ;  \n", f"    {ty} {v};"])
    src = f"u16 f(s16 arg0)\n{{\n    s32 temp;\n{decl}\n    if (c) {{\n" + "\n".join(sets) + "\n    }\n" + "\n".join(reads) + "\n}\n"
    if rng.random() < .2:
        src += f"u16 g(void)\n{{\n    {ty} {v};\n    {v} = 1 << {up};\n    t = {v} >> {up};\n}}\n"
    return [src, rng.choice(["f"] * 6 + ["g", "none"])]


FUNCTIONS = {"narrow_shift_repairs.variants": variants}
