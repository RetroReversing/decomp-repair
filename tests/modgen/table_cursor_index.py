"""Generators for table_cursor_index: a do-while with a counter and a cursor over a table, both stepped each pass."""


def args(rng):
    ind = "    "
    ctype = rng.choice(["s32", "s32", "u8", "s16", "u16", "void", "f32"])
    star = f"{ctype} *"
    table_kind = rng.choice(["array", "array", "pointer", "none", "scalar"])
    addr = "&" if table_kind in ("scalar", "none") or rng.random() < .3 else ""
    stride = rng.choice(["4", "4", "1", "2", "8", "0x10", "010" if rng.random() < .05 else "16"])
    cstep = rng.choice(["i += 1;", "i++;", "i += 1;"])
    body = []
    for _ in range(rng.randint(1, 3)):
        body.append(rng.choice([f"{ind}    *p = 0;", f"{ind}    x = *p + i;", f"{ind}    y = p[1];", f"{ind}    foo(&p);",
                                f"{ind}    p = 0;", f"{ind}    q = i;", f"{ind}    z = *p * 2;", f"{ind}    z = a * *p;"]))
    steps = [f"{ind}    {cstep}", f"{ind}    p += {stride};"]
    rng.shuffle(steps)
    pos = rng.randint(0, len(body))
    lines = body[:pos] + steps + body[pos:]
    if rng.random() < .15:
        lines.insert(rng.randint(0, len(lines)), f"{ind}    continue;")
    if rng.random() < .15:
        lines.insert(rng.randint(0, len(lines)), f"{ind}    if (a) goto L;")
        lines.insert(rng.randint(0, len(lines)), "L:")
    cond = rng.choice(["i < 4U", "i < 8", "p < 0x100", "i != 4"])
    tdecl = {"array": f"{ctype if ctype != 'void' else 'u8'} tab[16];\n", "pointer": f"{ctype if ctype != 'void' else 'u8'} *tab;\n",
             "none": "", "scalar": "s32 tab;\n"}[table_kind]
    after = rng.choice(["", "", f"{ind}bar(p);"])
    src = (tdecl + f"void func_80001(int a) {{\n{ind}s32 i;\n{ind}{star}p;\n{ind}s32 x;\n{ind}s32 y;\n{ind}s32 z;\n{ind}s32 q;\n"
           f"{ind}i = 0;\n{ind}p = {addr}tab;\n{ind}do {{\n" + "\n".join(lines) + f"\n{ind}}} while ({cond});\n{after}\n}}\n")
    asm = rng.choice(["", "", "addiu $v1, $v1, 4\njr $ra\n", "addiu $a0, $a0, 16\n", "addiu $a0, $a1, 1\n", "addiu $v0, $v0, 010\n" if rng.random() < .1 else "nop\n"])
    header = rng.choice(["", "", "extern s32 tab[16];\n"])
    return [src, rng.choice(["func_80001"] * 19 + ["other"]), asm, header]


FUNCTIONS = {"table_cursor_index.variants": args}
