"""Generators for loop_bound_pointer_local: `if (H[c] != 0) { do { ...; i++; } while (H[c] >= i); }` with H an array or pointer."""
from .wave3_m_common import func

TYPES = ["u32", "unsigned int", "s16", "int", "f32", "unsigned char", "struct S"]


def variants(rng):
    ty = rng.choice(TYPES)
    h, c, i = rng.choice([("H", "c", "i"), ("hist", "len", "n"), ("T", "k", "j")])
    pre = ""
    decl_kind = rng.randrange(4)
    if decl_kind == 0:
        pre = f"extern {ty} {h}[16];\n"
    elif decl_kind == 1:
        pre = f"{ty} {h}[];\n"
    elif decl_kind == 2:
        pre = f"{ty} *{h};\n"
    cond = rng.choice([f"{h}[{c}] >= {i}", f"{h}[{c}] > {i}", f"{h}[{c} ] >= {i} && x", f"{i} < {h}[{c}]", f"x >= {i}"])
    inner = rng.choice([f"        {i}++;", f"        {i}++;\n        foo({i});", f"        {c} = {i};", f"        {h}[{c}] = 0;", "        lim = 1;"])
    guard = rng.choice([f"if ({h}[{c}] != 0) {{", f"if ({h}[{c}] != 0) {{", f"if ({h}[ {c} ] != 0 ){{"])
    block = f"    {guard}\n{inner}\n    do {{\n        {i}++;\n    }} while ({cond});\n    }}"
    if rng.random() < .3:
        block = f"    {guard}\n        do {{\n{inner}\n        }} while ({cond});\n    }}"
    if rng.random() < .15:
        block += "\n    " + block.strip()
    if rng.random() < .05:
        block = block.replace("do {", "do {\n        int lim;", 1)
    params = f"{ty} *{h}, int {c}" if decl_kind == 3 else "int c"
    body = f"    int {i} = 1;\n{block}\n    return 0;"
    if rng.random() < .05:
        body = "    volatile int v;\n" + body
    src = pre + func(rng, body)
    src = src.replace("(void)", f"({params})", 1)
    header = rng.choice(["", "", f"extern {ty} {h}[16];\n"])
    return [src, "func_80001234" if rng.random() < .97 else "nothere", header]


FUNCTIONS = {"loop_bound_pointer_local.variants": variants}
