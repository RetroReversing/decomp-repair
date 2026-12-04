"""Generators for frame_block_init_order (tests/module_diff.py): an N64 start-up function's stack block filled for a call."""


def args(rng):
    # the block: a few locals the stores are spread over (m2c split them), constants in random slot order
    n = rng.randint(4, 8)
    slots = list(range(n))
    rng.shuffle(slots)
    comp = rng.choice([None, None, rng.randrange(n)])
    stores = []
    for k in slots:
        if k == comp:
            continue
        val = rng.choice(["0", "0x12", "0xC", "0x40", "0x100", "-1", "5U", "&D_80001000", "(&D_80001000)", "(s32) &D_80001000", "(u8) 3", "0x7FFFFFFF"])
        stores.append(f"    sp10[{k}] = {val};")
    local = rng.choice(["temp_v0", "temp_v1"])
    if comp is not None or rng.random() < .15:
        k = comp if comp is not None else rng.randrange(n)
        style = rng.random()
        if style < .5:
            stores.append(f"    {rng.choice(['D_80002000', 'D_80002004[1]'])} = {local};")
            stores.append(f"    {local} = {rng.choice(['D_80003000 + 0xF', 'D_80003000', 'a0 * 2'])};")
            stores.append(f"    sp10[{k}] = {local};")
        elif style < .75:
            stores.append(f"    {local} = D_80003000 + 0xF;")
            stores.append(f"    D_80002000 = {local};")
            stores.append(f"    sp10[{k}] = {local};")
        else:
            stores.append(f"    sp10[{k}] = D_80003000 << 2;")
    rng.shuffle(stores) if rng.random() < .3 else None
    if rng.random() < .5 and len(stores) > 3:
        i = rng.randrange(len(stores) - 2)
        stores[i] = "    do { " + stores[i].strip()
        stores[i + 1] = stores[i + 1].rstrip() + " } while (0);"
    if rng.random() < .06:
        stores.insert(rng.randrange(len(stores)), rng.choice(["    g(1);", "    sp10[1] = sp10[0];", "    x++;", "    sp10[0] = 9;"]))
    first = rng.randint(1, max(1, n // 2))
    decl = [f"    s32 sp10[{first}];"]
    off = 0x10 + 4 * first
    if rng.random() < .6:
        decl.append("    s32 *sp18;")
    decl.append(f"    s32 sp1C[{max(1, n - first)}];")
    decl.append(f"    u32 {local};")
    call = rng.choice(["    init(sp10);", "    init(0, sp10);", "    init(sp10, 1);", "    init(0);", "    init(a, b, sp10);"])
    src = "void f(void) {\n" + "\n".join(decl) + "\n\n" + "\n".join(stores) + "\n" + call + "\n}\n"
    asm = ["addiu $sp, $sp, -0x38"]
    order = list(range(n))
    rng.shuffle(order) if rng.random() < .5 else None
    for k in order:
        if rng.random() < .85:
            asm.append(f"sw $v0, {rng.choice([hex(0x10 + 4 * k), str(0x10 + 4 * k)])}($sp)")
    ra = rng.choice([0x10 + 4 * n, 0x10 + 4 * n + 4, 0x10 + 4 * n + 8, 0x10 + 4 * n + 20, 0x8])
    asm.append(f"sw $ra, {hex(ra)}($sp)")
    if rng.random() < .3:
        asm.append(f"sw $s0, {hex(ra + 4)}($sp)")
    return [src, rng.choice(["f"] * 20 + ["g"]), "\n".join(asm) if rng.random() < .96 else ""]


FUNCTIONS = {"frame_block_init_order.variants": args}
