"""Generators for walked_table_index_repairs (tests/module_diff.py): an m2c byte-cursor walk over parallel tables, plus a void tail that tests `(u8)local == 0`."""


def args(rng):
    kind = rng.choice(["s32", "s32", "u32", "s16", "u8", "int"])
    size = {"s32": 4, "u32": 4, "s16": 2, "u8": 1, "int": 4}[kind]
    stepsize = size if rng.random() < .9 else size * 2
    cur, cnt, off = "var_s2", "var_s1", "temp_s0"
    scale = rng.choice(["* 4", "*4", "<< 2", "* 0x10"])
    use = f"{off}"
    reads = rng.choice([f"x == *({kind} *){cur} && y == *(s32 *)(D_B + {use})", f"*({kind} *){cur} == 1", f"*({kind} *){cur} + *(s32 *)(D_B + {use}) > 0", f"{use} == 3", f"*({kind} *){cur}[1]"])
    inner = f"        temp_a0 = g(1);\n        {off} = {cnt} {scale};\n        if ({reads}) {{\n            h(1);\n        }}\n"
    if rng.random() < .12:
        inner += rng.choice(["        continue;\n", "        goto bad;\n", f"        {cnt} = 1;\n"])
    step = rng.choice([f"        {cur} += {stepsize};\n        {cnt} += 1;\n", f"        {cnt} += 1;\n        {cur} += {stepsize};\n", f"        {cur} += {stepsize}; {cnt} += 1;\n"])
    bound = rng.choice(["2U", "2", "0x10", "(u32) 3", "0", "n"])
    init = rng.choice([f"    {cnt} = 0;\n    {cur} = &D_A;\n", f"    {cur} = &D_A;\n    {cnt} = 0;\n", f"    {cnt} = 1;\n    {cur} = &D_A;\n"])
    pre = rng.choice(["", "    k();\n"])
    loop = f"{init}    do {{\n{inner}{step}    }} while ({cnt} < {bound});\n"
    tailtext = rng.choice(["    if ((u8)temp_s0 == 0) {\n        func();\n    }\n", "    if ((u8)temp_s0 == 0) {\n        func2(1, 2);\n    }\n", "    if (temp_s0 == 0) {\n        func();\n    }\n", ""])
    after = rng.choice(["", f"    use({cur});\n", f"    {off} = 2;\n"]) if rng.random() < .3 else ""
    decls = f"    char *{cur};\n    s32 {cnt};\n    s32 {off};\n    s32 temp_a0;\n"
    if rng.random() < .1:
        decls = decls.replace("char *", "s32 *")
    head = rng.choice([f"{kind} D_A;\ns32 D_B[4];\ns32 func(void);\n", f"extern {kind} D_A;\nextern s32 D_B[2];\ns32 func(void);\nvoid func2(s32 a, s32 b);\n", f"{kind} D_A;\nvoid func(void);\n"])
    ret = rng.choice(["void", "void", "void", "s32"])
    body = f"{pre}{loop}{after}{tailtext}"
    if rng.random() < .05:
        body += "    return;\n"
    src = f"{head}\n{ret} f(s32 x, s32 y)\n{{\n{decls}{body}}}\n"
    return [src, rng.choice(["f"] * 19 + ["other"])]


FUNCTIONS = {"walked_table_index_repairs.variants": args}
