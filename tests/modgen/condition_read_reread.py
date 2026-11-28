"""Generators for condition_read_reread (tests/module_diff.py): a narrow local holding a read and only tested in `if` conditions."""

TYPES = ["u16", "u16", "u8", "s16", "s8", "unsigned short", "unsigned  char", "short", "char", "s32", "u32"]


def block(rng, k):
    ty = rng.choice(TYPES)
    v = f"buttons{k}"
    read = rng.choice(["**gPad", "*gPad", "*(u16 *)p", "obj->state", "(*q)", "x", "foo()", "*g++"])
    test1 = rng.choice([f"{v} & code[step]", f"{v} & 0xFFFF", f"({v} & 0xFFFF)", f"{v} & 255", f"{v} & 0255", f"{v}"])
    test2 = rng.choice([f"{v}", f"{v} & 0xFF", f"{v} == 3"])
    mid = rng.choice(["", "", "step++;", "n = 1;", "g();", "p->a = 1;", f"{v} = 2;", "q++;"])
    decl = f"    {ty} {v};"
    lines = [f"    {v} = {read};", f"    if ({test1}) {{", f"        step++;", f"        {mid}" if mid else "        step++;", f"    }} else if ({test2}) {{", "        step = 0;", "    }"]
    if rng.random() < .15:
        lines.insert(0, "    if (c) {")
        lines.append("    }")
    if rng.random() < .1:
        lines.insert(1, f"    {v} = **gPad;")
    if rng.random() < .1:
        lines.append(f"    h({v});")
    return decl, lines


def args(rng):
    decls, body = [], []
    for k in range(rng.randint(1, 3)):
        d, b = block(rng, k)
        decls.append(d)
        body += b
    src = "void f(u16 **gPad, u8 *code) {\n    s32 step;\n    s32 n;\n" + "\n".join(decls) + "\n" + "\n".join(body) + "\n}\n"
    return [src, rng.choice(["f"] * 14 + ["zz"])]


FUNCTIONS = {"condition_read_reread.variants": args}
