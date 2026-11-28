"""Generators for guarded_assignment_head_hoist (tests/module_diff.py): range limits computed at the head, one assigned
inside the guard of a loop."""

GLOBALS = ["D_B8532", "D_B852C", "D_B8530", "D_B8534", "D_B8536", "D_B8538"]


def limit(rng, var, form):
    a, b = rng.sample(GLOBALS, 2)
    return form.format(v=var, a=a, b=b, n=rng.choice(["7", "7", "3"]))


def args(rng):
    names = ["temp_s0", "temp_s1", "temp_s2", "temp_s3"]
    ty = rng.choice(["s32", "s32", "u32", "int"])
    decls = [f"    {ty} {n};" for n in names]
    if rng.random() < .1:
        decls = [f"    s32 {names[0]}, *{names[1]};", f"    s32 {names[2]};", f"    s32 {names[3]};"]
    gl = "\n".join(f"extern {rng.choice(['s32', 's32', 's32', 'u16', 'void *'])} {g};" for g in GLOBALS)
    form = rng.choice(["{v} = ({a} - {b}) >> {n};", "{v} = (s32) ({a} - {b}) >> {n};", "{v} = ({a} + {b}) >> {n};", "{v} = {a} + 0x10;", "{v} = f({a});", "{v} = *p;", "{v} = ({a} - {b}) / 4;"])
    inner_var = names[-1] if rng.random() < .85 else names[0]
    head = ["    " + limit(rng, n, form if rng.random() < .85 else rng.choice(["{v} = {a} + 0x10;", "{v} = ({a} - {b}) >> 2;"])) for n in names[:-1] if n != inner_var][: rng.randint(1, 3)]
    inner = "        " + limit(rng, inner_var, form)
    mid = rng.choice(["", "", "    x = tbl[3];", "    call(1);", "    x = D_B8532 + 1;", "    y = 2;", "    temp_s2 = temp_s0 + 1;", "    D_B8532 = 3;"])
    guard = rng.choice(["if (count > 0) {", "if (count > 0) {", "if (count > 0) {\n        if (z) {", "while (count) {", "if (a) {"])
    close = "\n    }" if "if (z)" not in guard else "\n        }\n    }"
    use = f"        use({inner_var});"
    extra = rng.choice(["", "", "\n    else {\n        q = 1;\n    }"])
    src = f"{gl}\nvoid f(void)\n{{\n" + "\n".join(decls) + "\n" + "\n".join(head) + ("\n" + mid if mid else "") + f"\n    {guard}\n{inner}\n{use}{close}{extra}\n}}\n"
    header = rng.choice(["", "", "extern s32 D_B8534;\n/* c */ extern u8 D_B8536;", "// extern s32 D_B8532;\n"])
    if rng.random() < .08:
        src = src.replace("\n}\n", "}\n", 1)
    return [src, rng.choice(["f"] * 12 + ["g"]), header]


FUNCTIONS = {"guarded_assignment_head_hoist.variants": args}
