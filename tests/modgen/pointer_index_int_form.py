"""Generators for pointer_index_int_form: `p = &base[i];` / `p = base + i;` on declared 2/4/8-byte pointers and arrays."""
NAME = "func_80001234"
TYPES = ["s16", "u16", "short", "unsigned short", "unsigned   short", "s32", "u32", "int", "unsigned int", "f32", "float", "s64", "u64", "f64", "double", "u8", "char"]
DECLS = ["{t} {b}[10];", "extern {t} {b}[];", "{t} *{b};", "{t}   * {b} = 0;", "{t} {b};", "{t} {b}[3] = {{1,2,3}};", "extern {t} * {b};"]
INDEXES = ["i", "0", "4", "i + 1", "i*j", "n - 2", "i+3", "i  *  4", "p", "i * j + 1", "k"]
STMTS = ["{l} = &{b}[{i}];", "{l} = {b} + {i};", "s32 *{l} = &{b}[ {i} ];", "u8 * {l} = {b} + {i};", "{b} = {b} + {i};", "{l} = {b}+{i};", "{l} = &{b}[{i}]", "  {l} = {b} + {i} ;"]


def variants(rng):
    b = rng.choice(["base", "tab", "D_80001000"])
    t = rng.choice(TYPES)
    fn_decl = rng.choice(DECLS).format(t=t, b=b)
    file_decl = rng.choice(DECLS).format(t=rng.choice(TYPES), b=b)
    sig = rng.choice(["void", "void", f"{t} *{b}, s32 i", f"s32 a, {t} * {b}"])
    lines = []
    for _ in range(rng.randint(1, 4)):
        lines.append("    " + rng.choice(STMTS).format(l=rng.choice(["p", "q", "base"]), b=b, i=rng.choice(INDEXES)) + "\n")
    where = rng.choice(["file", "fn", "both", "none"])
    pre = (file_decl + "\n") if where in ("file", "both") else ""
    body = ("    " + fn_decl + "\n") if where in ("fn", "both") else ""
    head = rng.choice(["void %s(%s) {", "s32 %s(%s)\n{"]) % (NAME, sig)
    return [pre + head + "\n" + body + "".join(lines) + "}\n", NAME if rng.random() < .96 else "other"]


FUNCTIONS = {"pointer_index_int_form.variants": variants}
