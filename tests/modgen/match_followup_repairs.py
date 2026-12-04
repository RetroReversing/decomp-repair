"""Generators for match_followup_repairs (tests/module_diff.py): `copy = origin; origin--; if (copy != 0)` with spare word locals, and a call taking a declared pointer-returning getter."""


def args(rng):
    t = lambda: rng.choice(["s32", "int", "u32", "unsigned int", "signed int", "u8", "short", "unsigned  int"])
    decls = ["    " + rng.choice(["s32", "int", "u32", "unsigned int"] * 3 + ["u8", "short"]) + f" {v};" for v in ["a", "b", "c", "d", "e"] if rng.random() < .8]
    parts = ["a", "b", "c", "d", "e"]
    c, o = rng.choice(parts), rng.choice(parts)
    stmts = []
    if rng.random() < .8:
        guard = f"    {c} = {o};\n    {o}--;\n    if ({c if rng.random() < .93 else o} != 0) {{\n        x = 1;\n    }}"
        stmts.append(guard)
    if rng.random() < .3:
        stmts.insert(0, "    if (x) {\n    " + stmts[0].replace("\n    ", "\n        ") + "\n    }" if stmts else "    x = 2;")
    getter = rng.choice(["get", "fetch"])
    proto = rng.choice(["char *{g}(void);", "char *{g}();", "struct Foo *{g}(void);", "const char *{g}(void);", "char *{g}(int);"]).format(g=getter)
    ptype = proto.split(getter)[0].strip()
    protos = [proto]
    if rng.random() < .1:
        protos.append(proto.replace("char", "void"))
    ptr_decl = f"    {ptype} p;" if rng.random() < .85 else f"    {ptype} p, q;"
    pre = rng.choice(["    x = 0;\n", ""])
    call = rng.choice([f"    use(1, {getter}());", f"    use({getter}());", f"    use(1, {getter}(), 2);", f"    if (x) {{\n        use({getter}(), y);\n    }}", f"    use({getter}(), {getter}());", f"    use(1, z++, {getter}());", f"    (use)({getter}());", f"    use(1, {getter}())"])
    using_p = rng.choice(["", "", "    p = 0;\n"])
    body = "\n".join(decls + [ptr_decl, "    int x;"]) + "\n" + pre + "\n".join(stmts) + "\n" + using_p + call + "\n"
    if rng.random() < .05:
        body = "    volatile int v;\n" + body
    head = rng.choice(["", "", "", f"#define {getter}() 0\n", "#define use(a) a\n"])
    name = rng.choice(["f"] * 12 + ["g"])
    src = "\n".join(protos if rng.random() < .8 else []) + f"\nvoid {name}(int y) {{\n{body}}}\n"
    header = rng.choice(["", "", "", head, "\n".join(protos)])
    if rng.random() < .05:
        src += f"char *{getter}(void) {{ return 0; }}\n"
    return [src, "f", header]


FUNCTIONS = {"match_followup_repairs.variants": args}
