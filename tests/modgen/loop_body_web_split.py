"""Generators for loop_body_web_split: a vertex-builder loop whose block pointer is reassigned per record and whose constant holder is shared with a count."""


def fn(rng):
    star = rng.choice(["Vtx *", "Vtx *", "u8 *", "struct S *"])
    ptr = rng.choice(["v", "vtx"])
    nv = rng.choice(["nv", "cnt"])
    opener = rng.choice(["for (i = k = 0; i < count; i++) {", "while (i < count) {", "do {", "for (;;) {", "if (x) {"])
    closer = "}" if not opener.startswith("do") else "} while (i < count);"
    if rng.random() < .1:
        closer = "}"
    n = rng.randint(1, 4)
    decl = f"        {star}{ptr} = &T[k++ + base];\n"
    extra = rng.choice(["", "", f"        s32 q = 4;\n", "        s32 w;\n"])
    recs = []
    for j in range(n):
        lit = rng.choice(["0x80", "0", "5", "-1", "7U"])
        stmt = f"        {ptr} = &T[k++ + base];\n" if j < n - 1 or rng.random() < .8 else f"        {ptr} = {rng.choice(['p', ptr + ' + 1', 'foo(' + ptr + ')'])};\n"
        if j == 0:
            stmt = ""
        recs.append(f"{stmt}        {ptr}->ob[0] = {j};\n        {nv} = {lit};\n        {ptr}->cn[3] = {nv};\n")
    after = rng.choice([f"    {nv} = k;\n", f"    {nv} = {nv} + 1;\n", f"    D = {nv};\n", "", f"    {nv} = 3;\n"])
    if rng.random() < .1:
        recs.append(f"        {nv} += 2;\n")
    if rng.random() < .08:
        recs.append(f"        q = &{ptr};\n")
    head_decl = f"    s32 i, count, k, base;\n" if rng.random() < .3 else "    s32 i;\n    s32 count;\n    s32 k;\n    s32 base;\n"
    nv_decl = f"    s32 {nv};\n" if rng.random() < .95 else f"    s32 {nv} = 0;\n"
    hdr = rng.choice([opener, opener, opener.replace("count", nv)])
    glue = rng.choice(["", "", "", "    goto end;\n", "end:\n"])
    return (f"void f(s32 x, Vtx *T) {{\n{head_decl}{nv_decl}{glue}    {hdr}\n{decl}{extra}{''.join(recs)}    {closer}\n{after}}}\n")


def args(rng):
    return [fn(rng), "f" if rng.random() < .95 else "g"]


FUNCTIONS = {"loop_body_web_split.variants": args}
