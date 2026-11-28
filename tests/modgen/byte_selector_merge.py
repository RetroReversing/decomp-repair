"""Generators for byte_selector_merge (tests/module_diff.py): a byte loaded into a raw local, masked into a selector,
sometimes reloaded at a loop tail, with variants that block the merge (a stale read, a wide pointer, an address taken)."""

TYPES = ["long", "s32", "u32", "int", "unsigned int", "unsigned", "signed", "s16"]
MASKS = ["255", "0xFF", "0xff", "255U", "0XFF"]


def args(rng):
    name = rng.choice(["walk"] * 8 + ["Foo::bar"])
    ptr = rng.choice(["u8 *p"] * 6 + ["s16 *p", "unsigned char *p", "u8 *q"])
    pn = "q" if "q" in ptr.split("*")[-1] else "p"
    raw, op, rl, nx = "raw", rng.choice(["opcode", "op"]), "reload", "next"
    decl = lambda n: f"  {rng.choice(TYPES)} {n};\n"
    body = decl(raw) + decl(op)
    use_reload = rng.random() < .6
    if use_reload:
        body += decl(rl)
    if rng.random() < .3:
        body += decl(nx)
    load = lambda v: rng.choice([f"  {v} = *{pn};\n", f"  {v} = {pn}[0];\n", f"  {v} = {pn}[i];\n", f"  {v} = *{pn}++;\n"])
    body += load(raw)
    body += f"  {op} = {raw} & {rng.choice(MASKS)};\n"
    if rng.random() < .3:
        body += f"  {raw} = {raw} & 255;\n" if rng.random() < .5 else f"  {raw} = {op} & 255;\n"
    if rng.random() < .25:
        body += f"  {nx} = {pn}[1];\n  *o = {raw};\n"
    if rng.random() < .15:
        body += f"  q2 = &{raw};\n"
    body += f"  while ({op} != 12)\n  {{\n    switch ({op})\n    {{\n    case 1: *o += {raw}; break;\n    case 2: {pn} += 2; break;\n    }}\n"
    if use_reload:
        body += f"    {rl} = *{pn};\n    {op} = {rl} & 255;\n" if rng.random() < .8 else f"    {rl} = {raw};\n"
    body += "  }\n"
    if rng.random() < .35:
        body += f"  if ({rl if use_reload else raw} || o) {{ *o = 1; }} else {{ *o = 1; }}\n"
    return [f"void {name}({ptr}, s32 *o)\n{{\n{body}}}\n", name if rng.random() < .95 else "g"]


FUNCTIONS = {"byte_selector_merge.variants": args}
