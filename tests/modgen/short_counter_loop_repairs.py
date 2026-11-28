"""Generators for short_counter_loop_repairs (tests/module_diff.py): m2c's shifted halfword counter loops (one or two of them,
with random mutations that break each condition of the shape)."""


def loop(rng, ind="    "):
    temp, cnt, sh = rng.choice(["temp_v0", "t"]), rng.choice(["var_s0", "c"]), rng.choice(["var_a0", "s"])
    start = rng.choice(["0", "0", "1", "12"])
    limit = rng.choice(["4", "4", " 4 ", "n", "count + 1"])
    call = rng.choice([f"h({sh} >> 0x10, 2);", f"h(({sh} >> 0x10), 2);", f"h({sh}, 2);", f"h({sh} >> 0x10, {sh} >> 0x10);", "h(1);",
                       f"h({cnt});", f"h({temp});"])
    lines = [f"{ind}{sh} = {start} << 0x10;", f"{ind}do {{", f"{ind}    {call}", f"{ind}    {temp} = {cnt} + 1;",
             f"{ind}    {cnt} = {temp};", f"{ind}    {sh} = {cnt} << 0x10;", f"{ind}}} while ({temp} < {limit});"]
    r = rng.random()
    if r < .06:
        lines[3] = lines[3].replace("+ 1", "+ 2")
    elif r < .1:
        lines[4] = lines[4].replace(f"{cnt} = ", f"{sh} = ")
    elif r < .13:
        lines[6] = lines[6].replace("<", ">")
    elif r < .16:
        lines.insert(2, f"{ind}    if (x) {{")
    pre = rng.choice([[f"{ind}{cnt} = {start};", f"{ind}g();"], [f"{ind}{cnt} = {start};"], [f"{ind}g();"], [f"{ind}{cnt} = 0;"], []])
    between = rng.choice([[], [], [f"{ind}g();"]]) 
    return temp, cnt, sh, pre + [lines[0]] + between + lines[1:]


def variants(rng):
    out_lines, decls = [], []
    for k in range(rng.choice([1, 1, 1, 2, 3])):
        temp, cnt, sh, ls = loop(rng)
        ty = rng.choice(["s16", "s16", "s16", "short", "s32"])
        decls += [f"    {ty} {temp};", f"    s32 {cnt};", f"    s32 {sh};"]
        out_lines += ls
    body = "\n".join(decls) + "\n\n" + "\n".join(out_lines) + "\n"
    if rng.random() < .1:
        body = body.replace("    s16", "    /* s16 */ s16", 1)
    src = "void f(void) {\n" + body + "}\n"
    if rng.random() < .05:
        src = src.replace("{\n", "{\n    {\n", 1)
    if rng.random() < .05:
        src = src.replace("\n", "\r\n")
    return [src, rng.choice(["f"] * 20 + ["g"])]


FUNCTIONS = {"short_counter_loop_repairs.variants": variants}
