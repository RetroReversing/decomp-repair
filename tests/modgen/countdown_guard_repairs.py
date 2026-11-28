"""Generators for countdown_guard_repairs (tests/module_diff.py): functions with one `while (count--) { ... }` over a u32/unsigned count."""
NAME = "run"


def variants(rng):
    c = rng.choice(["n", "count", "i"])
    typ = rng.choice(["u32", "unsigned int", "u32", "s32", "unsigned  int", "u16"])
    ptr = rng.choice(["", "", "", "*"])
    body = rng.choice(["*p++ = 0;", "x += 1;", "if (x) { y = 2; }", "break;", "goto out;", "x = n;", "foo(&n);", "{ int z; z = 1; }"])
    where = rng.choice(["param", "param", "local", "none"])
    params = f"u8 *p, {typ} {ptr}{c}" if where == "param" else "u8 *p"
    local = f"  {typ} {ptr}{c};\n" if where == "local" else ""
    if where == "local" and rng.random() < .5:
        local += f"  {c} = 5;\n"
    pre = rng.choice(["", "", "  x = 1;\n", "  if (a) \n", "  y = 3;\n"])
    post = rng.choice(["", "", "  else z = 1;\n", "  return;\n"])
    guard = rng.choice([f"while ({c}--)"] * 6 + [f"while ( {c} -- )", f"while ({c})", f"do {{ x = 1; }} while ({c}--);"])
    src = f"void {NAME}({params})\n{{\n{local}{pre}  {guard} {{\n    {body}\n  }}\n{post}}}\n"
    header = rng.choice(["", "", "typedef unsigned int u32;", "typedef unsigned short u32;", "#if X\n#endif", "#define n 1", "typedef unsigned int u32;\ntypedef unsigned int u32;"])
    return [src, NAME, header]


FUNCTIONS = {"countdown_guard_repairs.variants": variants}
