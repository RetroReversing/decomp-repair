"""Generators for named_symbol_block_copy (tests/module_diff.py): m2c's labelled copies into stack scalars (shape of tests/test_named_symbol_block_copy.py)."""

CTYPES = {"s8": ("signed char", 1), "u8": ("unsigned char", 1), "s16": ("short", 2), "s32": ("int", 4)}


def args(rng):
    extern, decls, stmts, tail = [], [], [], []
    addr = 0x80001000
    slot = 0x60
    n_runs = rng.randint(1, 3)
    pointers = []
    for r in range(n_runs):
        count = rng.randint(1, 4)
        kind = rng.choice(list(CTYPES))
        ctype, width = CTYPES[kind]
        if rng.random() < .15:
            kind = "s32"
        names = []
        for k in range(count):
            a = addr + k * width
            nm = f"D_{a:08X}" if rng.random() < .9 else f"D_X_{a:08X}"
            extern.append(f"extern {ctype} {nm};")
            names.append(nm)
            decls.append(f"    {kind} sp{slot + k * width:X};" + (" /* x */" if rng.random() < .1 else ""))
        use_ptr = rng.random() < .6
        if use_ptr:
            p = f"__base_{names[0]}"
            pointers.append(p)
            stmts.append(f"    {p} = &{names[0]};")
        for rep in range(rng.choice([1, 1, 2])):
            for k in range(count):
                sl = slot + k * width
                if k == 0 and use_ptr:
                    v = rng.choice([f"(*{p})", f"*{p}"])
                    if rng.random() < .3:
                        v = f"({kind}) " + v
                else:
                    v = names[k] if rng.random() > .05 else names[-1]
                if rng.random() < .05:
                    sl += 4
                stmts.append(f"    sp{sl:X} = {v};")
            if rng.random() < .5:
                stmts.append(f"    draw(&sp{slot:X}" + (f", &sp{slot + width:X}" if rng.random() < .3 and count > 1 else "") + ");")
        addr += 0x10
        slot += rng.choice([0x8, 0x10, 0x4, 0x20])
    if rng.random() < .3:
        decls.append("    char sp20[0x40];")
    if rng.random() < .3:
        decls.append(f"    s32 sp{slot + 0x30:X};")
    ptrs = [f"    signed char *{p};" for p in pointers] if rng.random() < .85 else []
    body = "\n".join(ptrs + decls + [""] + stmts)
    if rng.random() < .15:
        body += "\n    draw(&sp1C);"
    src = "\n".join(extern) + "\n\nvoid banner(void) {\n" + body + "\n}\n"
    asm = rng.choice(["", "addiu $sp, $sp, -0xB0\nsw $ra, 0xAC($sp)\nsw $s0, 0xA8($sp)\n", "sw $s0, 0x8C($sp)\n", "sw $fp, 0x1A8($sp)\nsw $s1, 012($sp)\n" if rng.random() < .05 else "sw $s1, 0x70($sp)\n"])
    return [src, rng.choice(["banner"] * 20 + ["x"]), asm]


FUNCTIONS = {"named_symbol_block_copy.variants": args}
