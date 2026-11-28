"""Generators for float_pun_depun (tests/module_diff.py): pun union locals stored into integer arrays."""


def args(rng):
    union = rng.choice([
        "typedef union {\n  f32 f;\n  u32 i;\n} Pun;\n",
        "typedef union Pun_u { float f; s32 i; } Pun;\n",
        "typedef union { f32 f; u32 i; f32 g; } Pun;\n",
        "typedef union { f32 f; unsigned int i; } Pun;\n",
        "typedef union { u32 i; u32 j; } Pun;\n",
    ])
    puns = [f"p{k}" for k in range(rng.randint(1, 3))]
    fl = [f"f{k}" for k in range(rng.randint(0, 4))]
    arrays = [f"arr{k}" for k in range(rng.randint(1, 2))]
    lines = []
    decl = "  " + rng.choice(["Pun", "Pun"]) + " " + ", ".join(puns) + ";\n"
    if rng.random() < .2:
        decl = decl.replace(", ", ",") 
    if fl and rng.random() < .8:
        decl += "  f32 " + ", ".join(fl) + ";\n"
    elif fl:
        decl += "".join(f"  float {n};\n" for n in fl)
    for a in arrays:
        decl += f"  {rng.choice(['u32', 'u32', 's32', 'int'])} {a}[{rng.randint(1, 4)}];\n"
    for p in puns:
        a = rng.choice(arrays)
        k = rng.random()
        lines.append(f"  {p}.f = {rng.choice(['1.0f', 'x * 2.0f'])};")
        if k < .75:
            lines.append(f"  {a}[{rng.randint(0, 2)}] = {p}.i;")
        elif k < .85:
            lines.append(f"  y = {p}.i;")
        elif k < .92:
            lines.append(f"  {p} = *(Pun *)ptr;")
        elif k < .96:
            lines.append(f"  {p} = other;")
        else:
            lines.append(f"  {a}[1] = ({rng.choice(['Pun', 'u32'])} *) {p};")
    if rng.random() < .3:
        lines.append(f"  q = ({'Pun'} *)arr0;")
    if rng.random() < .1:
        lines.append(f"  arr0[0] = 3;")
    for n in fl:
        lines.append(f"  {n} = x;")
    src = (union if rng.random() < .93 else "") + "void handler(f32 x)\n{\n" + decl + "\n".join(lines) + "\n}\n"
    return [src, rng.choice(["handler"] * 20 + ["nope"])]


FUNCTIONS = {"float_pun_depun.variants": args}
