"""Generators for stack_locals_one_array (tests/module_diff.py): m2c stack pieces `spNN` that one call receives as a block."""
import random as _random  # noqa: F401


def decl(rng, off):
    """(declaration text, words it spans)."""
    kind = rng.choice(["scalar"] * 3 + ["array"] * 4 + ["pointer"] * 2 + ["bad"] * (1 if rng.random() < .3 else 0) + ["scalar"])
    if kind == "array":
        n = rng.choice([1, 2, 2, 3, 6, 0])
        return f"    {rng.choice(['s32', 'u32', 'int', 'u32'])} sp{off:X}[{n}];\n", max(n, 1)
    if kind == "pointer":
        return f"    {rng.choice(['M2C_UNK', 'void', 'u8'])} *sp{off:X};\n", 1
    if kind == "bad":
        return f"    {rng.choice(['f32', 'u16', 's16', 'char'])} sp{off:X}{rng.choice(['', '[2]'])};\n", 1
    return f"    {rng.choice(['s32', 'u32', 'M2C_UNK', 'M2C_UNK32', 'int'])} sp{off:X};\n", 1


def args(rng):
    base = rng.choice([0x10, 0x18, 0x20, 0x1C])
    offs, decls = [], []
    at = base
    for _ in range(rng.choice([2, 3, 3, 4])):
        offs.append(at)
        text, words = decl(rng, at)
        if not decls and rng.random() < .7:
            text, words = f"    {rng.choice(['s32', 'u32'])} sp{at:X}[{rng.choice([2, 2, 3])}];\n", 0
            words = int(text.split("[")[1].split("]")[0])
        decls.append((at, text))
        at += 4 * words + (rng.choice([4, 8, 0x10, 0x30]) if rng.random() < .2 else 0)
    pad = rng.choice(["", "", "    char frame_pad[8];\n", "    u8 pad2[4];\n"])
    text = "".join(d for _, d in decls)
    if pad and len(decls) > 1:
        cut = text.index("\n", len(decls[0][1]) - 1) + 1
        text = text[:cut] + pad + text[cut:]
    body = []
    for off, d in decls:
        n = f"sp{off:X}"
        if "[" in d:
            body.append(f"    {n}[{rng.choice([0, 1, 2, 3])}] = {rng.choice(['0', 'arg0', '0xC', 'arg1'])};")
            if rng.random() < .15:
                body.append(f"    {n}[arg0] = 1;")
            if rng.random() < .1:
                body.append(f"    {n}[7] = 1;")
        elif "*" in d:
            body.append(f"    {n} = {rng.choice(['&D_80001000', 'arg0', '0'])};")
            if rng.random() < .3:
                body.append(rng.choice([f"    {n} += 4;", f"    {n}++;", f"    {n}--;", f"    h({n}->x);", f"    k({n});"]))
        else:
            body.append(f"    {n} = {rng.choice(['0', 'arg0', '0x40'])};")
            if rng.random() < .2:
                body.append(f"    k({n});")
    first = f"sp{offs[0]:X}"
    firstdecl = decls[0][1]
    arr = "[" in firstdecl and "[0]" not in firstdecl
    call = rng.choice([f"    g({first});" if arr else f"    g(&{first});"] * 8 + [f"    g({first});"] + [f"    g(&{first});", "    g(0);", f"    g({first}, sp{offs[-1]:X});", f"    g(&sp{offs[-1]:X});"])
    if rng.random() < .1:
        call = f"    g(&{first}[1]);"
    src = "void f(s32 arg0, s32 arg1) {\n" + text + "\n" + "\n".join(body) + "\n" + call + "\n}\n"
    return [src, rng.choice(["f"] * 20 + ["h"])]


FUNCTIONS = {"stack_locals_one_array.variants": args}
