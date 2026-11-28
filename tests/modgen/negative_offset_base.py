"""Generators for negative_offset_base (tests/module_diff.py): pointer locals read/written below themselves, initialised or
assigned later, with mutations (reassigned, shadows, other scalars, big or zero-padded offsets, asm)."""


def variants(rng):
    p = rng.choice(["p", "ptr", "q"])
    ty = rng.choice(["u8", "u8", "s16", "f32", "unsigned char", "signed short", "float", "void", "u32"])
    offs = [rng.choice(["4", "3", "2", "1", "0x10", "0X2", "8", "0", "1024", "1025", "010", "00"] if rng.random() < .3 else ["4", "3", "2", "1", "0x10", "8"])
            for _ in range(rng.choice([1, 2, 3]))]
    uses = [f"    {p}[-{o}] = v;" for o in offs] + rng.choice([[f"    {p}[0] += 1;"], [f"    x = {p}[2];"], [], [f"    {p}[ - 3 ] = 1;"]])
    if rng.random() < .1:
        uses.append(f"    obj.{p}[-1] = 2;")
    if rng.random() < .08:
        uses.append(f"    use(&{p});")
    if rng.random() < .08:
        uses.append(f"    {p} += 1;")
    if rng.random() < .05:
        uses.append("    asm(\"nop\");")
    mode = rng.random()
    if mode < .4:
        decl = f"    {ty} *{p} = {rng.choice(['D_80000104', '&D_80000104', 'x'])};"
        body = [decl, ""] + uses
    elif mode < .55:
        body = [f"    {ty} *{p};", f"    {ty} *{p}_head;" if rng.random() < .1 else "", f"    {p} = D_80000104;"] + uses
    elif mode < .7:
        body = [f"    {ty} *{p};", "    s32 i;", "", f"    {p} = D_80000104;", f"    i = {p}[0];"] + uses
    elif mode < .8:
        body = [f"    {ty} *{p};", "    if (c) {", f"        {p} = D_80000104;", "    }"] + uses
    elif mode < .9:
        body = [f"    {ty} *{p};", f"    use({p}[-2]);", f"    {p} = D_80000104;"] + uses
    else:
        body = [f"    {ty} *{p};", f"    {p} == 1;", f"    {p} = D_80000104;"] + uses
    src = "void f(u8 v) {\n" + "\n".join(body) + "\n}\n"
    if rng.random() < .05:
        src = src.replace("    ", "\t")
    if rng.random() < .04:
        src = "#define X 1\n" + src.replace("void f", "void g")
    return [src, rng.choice(["f"] * 20 + ["g"])]


FUNCTIONS = {"negative_offset_base.variants": variants}
