"""Generators for measured_kmc_byte_index_local (tests/module_diff.py): 20-40 listing rows holding the `move $a1, $a0` / `andi` changes, and
`s32 f(u8 arg) { s32 i; s32 j; i = arg & 7; ... (i & 0xFF) ... j = i & 0xFF; ... j ... }` bodies with the refusals."""
NAME = "func_80001234"


def variants(rng):
    rows = []
    for k in range(rng.randint(20, 40) if rng.random() < .95 else rng.choice([12, 60])):
        rows.append([rng.choice([" ", " ", "i", "r"]), f"lw $t{k % 8}, {4 * k}($sp)" if rng.random() < .9 else "", f"sw $t{k % 8}, {4 * k}($sp)" if rng.random() < .9 else ""])
    if rng.random() < .93:
        rows[2] = ["i", "", "move $a1, $a0"]
    if rng.random() < .93:
        rows[5] = ["r", "andi $a0, $a0, 7", "andi $a0, $a1, 7"]
    if rng.random() < .93:
        rows[8] = [" ", "andi $v0, $a1, 255" if rng.random() < .95 else "andi $v0, $a1, 0xff", "nop"]
    elif rng.random() < .5:
        rows[8] = [" ", "andi $v0, $a1, 0xff", "nop"]
    arg, i, j = rng.sample(["a", "arg0", "idx", "i", "j", "copy", "k"], 3)
    ty = rng.choice(["s32"] * 8 + ["u32"])
    decls = f"    {ty} {i};\n"
    if rng.random() < .85:
        decls += f"    {ty if rng.random() < .9 else 'int'} {j};\n"
    init = f"    {i} = {arg} & 7;\n" if rng.random() < .95 else f"    {i} = {arg} & 3;\n"
    uses = [f"    x = tab[{i} & 0xFF];\n", f"    y = tab2[{i} & 0xFF];\n"]
    if rng.random() < .1:
        uses.append(f"    z = {i} & 0xFF;\n")
    reuse = rng.random() < .75
    if reuse and rng.random() < .85:
        uses = uses[:1]
    if reuse:
        mid = f"    {j} = {i} & {rng.choice(['0xFF', '0xff', '0XfF'])};\n"
        tail = "".join(f"    out{n} = tab{n}[{j}];\n" for n in range(rng.randint(1, 4)))
        if rng.random() < .1:
            tail += f"    p = &{j};\n"
        if rng.random() < .1:
            tail += f"    {j}++;\n"
        if rng.random() < .1:
            tail = f"    pre = {j};\n" + mid + tail
        body = decls + init + "".join(uses) + mid + tail
    else:
        body = decls + init + "".join(uses)
    if rng.random() < .07:
        body = "    volatile int v;\n" + body
    ret = f"    return {i} & 0xFF;\n" if rng.random() < .3 else "    return 0;\n"
    if rng.random() < .1:
        body = body.replace(f"{i} & 0xFF", f"{i} & 0xFF", 1)
    head = f"s32 {NAME}(u8 {arg})" if rng.random() < .95 else f"s32 {NAME}(u16 {arg})"
    src = f"{head} {{\n{body}{ret}}}\n"
    if rng.random() < .07:
        src = src.replace(f"{i} = {arg}", f"{i} += {arg}")
    header = rng.choice([""] * 9 + [f"#define {j} 1\n"])
    return [src, NAME if rng.random() < .96 else "zz", header, rows]


FUNCTIONS = {"measured_kmc_byte_index_local.variants": variants}
