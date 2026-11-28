"""Generators for loop_head_base_set (tests/module_diff.py): a pointer local holding one global array's address."""
from . import common


def variants(rng):
    p = rng.choice(["p", "ptr", "base"])
    g = rng.choice(["D_80001000", "table", "D_8000ABCD", "arr"])
    ty = rng.choice(["s32", "u8", "const s32", "struct S", "unsigned char"])
    value = rng.choice([g, g, f"(s32 *) {g}", f"&{g}", f"&{g}[0]", f"{g}[0]", "other", "(T *)q"])
    decl_g = rng.choice([f"extern s32 {g}[];", f"extern s32 {g}[4][4];", f"extern s32 {g};", "", f"extern s32 {g}[3];"])
    head = [f"    {ty} *{p};", "    s32 i;"]
    if rng.random() < .1:
        head.append(f"    {ty} *{p};")
    pre = rng.choice([[f"    {p} = {value};"], [], [f"    {p} = {value};", f"    {p} = {value};"], [f"    {p} = other;"]])
    cond = rng.choice([f"{p}[i] != 0", f"({p} = {value})[i] != 0", "i < 8", f"(i < 8) && {p}[i]"])
    kind = rng.choice(["while", "for", "do"])
    inner = [f"        r += {p}[i];", f"        s = *{p};"] if rng.random() < .85 else ["        r += 1;"]
    inner = [x for x in inner if rng.random() < .9] or inner
    if rng.random() < .15:
        inner.append(f"        {p} = {value};")
    if rng.random() < .1:
        inner.append(f"        {p}++;")
    if rng.random() < .08:
        inner.append(f"        q = &{p};")
    if rng.random() < .1:
        inner.append(f"        {p} = {value}, i++;")
    if kind == "while":
        loop = [f"    while ({cond}) {{"] + inner + ["    }"]
    elif kind == "for":
        loop = [f"    for (i = 0; {cond}; i++) {{"] + inner + ["    }"]
    else:
        loop = ["    do {"] + inner + [f"    }} while ({cond});"]
    post = rng.choice([[], [f"    r += {p}[0];"], [f"    {p} = {value};"]])
    body = head + pre + loop + post
    name = "func_80001234" if rng.random() < .95 else "missing"
    if rng.random() < .05:
        body.append(common.c_text(rng, 4))
    return [decl_g + "\nvoid " + name + "(void) {\n" + "\n".join(body) + "\n}\n", name]


FUNCTIONS = {"loop_head_base_set.variants": variants}
