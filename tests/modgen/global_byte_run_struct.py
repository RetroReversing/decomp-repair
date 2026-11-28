"""Generators for global_byte_run_struct (tests/module_diff.py): runs of `local = D_8000xxxx;` byte/halfword copies with the
extern and local declarations the repair reads, and mutations of each condition."""

KINDS = [("u8", 1), ("s8", 1), ("char", 1), ("unsigned char", 1), ("s16", 2), ("u16", 2), ("unsigned  short", 2), ("s32", 4)]


def args(rng):
    kind, size = rng.choice(KINDS[:7] if rng.random() < .93 else KINDS)
    n = rng.randint(1, 5) if rng.random() < .95 else rng.randint(8, 10)
    base = rng.randint(0x80003800, 0x80003900)
    step = size if rng.random() < .9 else rng.choice([1, 2, 4])
    addrs = [base + i * step for i in range(n)]
    ext = "".join(f"extern {kind if rng.random() < .93 else 'u32'} D_{a:08X};\n" for a in addrs if rng.random() < .95)
    locs = [f"sp{18 + i:X}" for i in range(n)]
    decl = "".join(f"    {kind if rng.random() < .95 else 's32'} {l};\n" for l in locs if rng.random() < .96)
    copies = "\n".join(f"    {l} = D_{a:08X};" for l, a in zip(locs, addrs))
    extra = rng.choice(["", "", "    word = D_80003F00;\n", "    sp99 = D_80003F04;\n"])
    use = rng.choice(["    draw(&sp18);\n", "    draw(&sp18);\n", "    draw(&sp18); x = sp18;\n", "    y = sp19;\n", "    draw(&sp18[1]);\n", ""])
    sep = rng.choice(["\n", "\n", "\n    /* c */\n", "\n    foo();\n"]) if rng.random() < .1 else "\n"
    body = copies.replace("\n", sep) + "\n" + extra + use
    if rng.random() < .1:
        body += copies.split("\n")[0] + "\n"
    src = f"{ext}\nvoid f(void) {{\n{decl}{body}}}\n"
    if rng.random() < .05:
        src += f"extern u8 D_{base:08X};\n"
    return [src, rng.choice(["f"] * 19 + ["g"])]


FUNCTIONS = {"global_byte_run_struct.variants": args}
