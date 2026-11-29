"""Generators for array_index_cursor (tests/module_diff.py): fill loops `A[i] = v; i++;` over an extern array."""


def source(rng, name, arr="tbl"):
    arr = arr if rng.random() < .93 else "buf"
    i = rng.choice(["i", "j"])
    value = rng.choice(["0", "1", "x", "x + 1", "0", "0", "g()", "0xFF", f"{i}"] if rng.random() < .3 else ["0", "1", "x", "0xFF"])
    step = rng.choice([f"{i}++;"] * 6 + [f"++{i};", f"{i} += 1;", f"{i} += 2;", f"{i}--;"])
    store = rng.choice([f"{arr}[{i}] = {value};"] * 5 + [f"{arr}[ {i} ] = {value} ;", f"{arr}[{i}] == 1;", f"other[{i}] = 0;"])
    extra = rng.choice(["", "", "", "", "x = 2;", f"{arr}[0] = 3;", f"{i} = 0;"])
    init = rng.choice([f"{i} = 0;", f"{i} = 0;", f"{i} = n;", "", f"{i}++;"])
    loop = rng.choice([
        f"do {{\n        {store}\n        {extra}\n        {step}\n    }} while (({i} >> 8) == 0);",
        f"while ({i} < 64) {{\n        {store}\n        {step}\n        {extra}\n    }}",
        f"for (; {i} < n; ) {{\n        {store} {step}\n    }}",
        f"do {{ if (x) {{ {store} }} {step} }} while ({i} < 9);",
    ])
    after = rng.choice(["", f"x = {i};", f"{arr}[1] = 0;", ""])
    return f"void {name}(s32 n) {{\n    s32 {i};\n    s32 x;\n    {init}\n    {loop}\n    {after}\n}}\n"


def args(rng):
    arr_t = rng.choice(["u8", "s16", "unsigned char", "s32"])
    hdr = ""
    arr = rng.choice(["D_80108FA0", "tbl", "buf"])
    src = source(rng, "f", arr)
    decl = "extern " + rng.choice(["", "const "]) + arr_t + " " + arr + "[256];\n"
    if rng.random() < .5:
        hdr = decl
    elif rng.random() < .9:
        src = decl + src
    if rng.random() < .1:
        hdr = "/* extern u8 tbl[3]; */ " + hdr
    return [src, rng.choice(["f"] * 19 + ["g"]), hdr]


FUNCTIONS = {"array_index_cursor.variants": args}
