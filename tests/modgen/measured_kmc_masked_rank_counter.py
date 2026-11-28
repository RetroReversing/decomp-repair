"""Generators for measured_kmc_masked_rank_counter (tests/module_diff.py): the test's rank loop with its restrictions broken one at a time."""


def source(rng):
    rank = rng.choice(["rank", "count", "n"])
    idx = rng.choice(["index", "i", "k"])
    start = rng.choice(["4"] * 12 + ["5"])
    bound = rng.choice(["4U"] * 6 + ["4", "8U", "4u"])
    mask = rng.choice(["0xFF", "0xff", "0XFF", "0xF"] if rng.random() < .1 else ["0xFF"])
    body = (f"    s32 {rank};\n    s32 {idx};\n    {rank} = {start};\n    {idx} = 0;\n    do {{\n        if (test(p, {idx})) {rank} -= 1;\n"
            f"        {idx} += 1;\n    }} while ((u32) ({idx} & 0xFF) < {bound});\n    return ({rank} - 1) & {mask};\n")
    r = rng.random()
    if r < .04:
        body = body.replace(f"{rank} = {start};", f"{rank} = {start}; use({rank});")
    elif r < .08:
        body = body.replace(f"{idx} += 1;", f"{idx} += 1; {idx} = 8;")
    elif r < .12:
        body = body.replace(f"{idx} += 1;", f"{idx} += 1; ++{idx};")
    elif r < .16:
        body = body.replace(f"test(p, {idx})", f"test(p, &{idx})")
    elif r < .2:
        body = body.replace(f"s32 {rank};", f"volatile s32 {rank};")
    elif r < .23:
        body = body.replace(f"{idx} = 0;", f"{idx} = 0; if (x) goto out;")
    elif r < .26:
        body = f"    s32 {idx} = 1;\n" + body
    elif r < .29:
        body = body.replace(f"return ({rank}", f"return ({idx}")
    pre = rng.choice(["", "", "#define x 1\n"]) if rng.random() < .1 else ""
    return pre + "s32 f(void *p) {\n" + body + "}" + rng.choice(["", "", "", "\n"])


def variants(rng):
    rows = [["|", "bnel $v0, $zero, 0x50", "subu $a2, $a2, $v0"], ["<", "addiu $a2, $a2, -1", ""]]
    r = rng.random()
    if r < .08:
        rows = rows[:1]
    elif r < .13:
        rows[0][1] = "bnel $v0, $zero, 0x50"
        rows[0][2] = "subu $a3, $a3, $v0"
    elif r < .18:
        rows[1][1] = "addiu $a2, $a2, 0xff"
    elif r < .2:
        rows[1][0] = " "
    if rng.random() < .3:
        rows.insert(rng.randint(0, len(rows)), [" ", "nop", "nop"])
    header = rng.choice(["", "", "", "s32 rank;", "#define index 3", "extern s32 count;"])
    return [source(rng), rng.choice(["f"] * 9 + ["g"]), header, [tuple(x) for x in rows]]


FUNCTIONS = {"measured_kmc_masked_rank_counter.variants": variants}
