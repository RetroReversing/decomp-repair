"""Generators for goto_join_argument_copy (tests/module_diff.py): m2c's switch arms that set a call's other arguments and
`goto` a shared `join: call(obj, var_a1, var_a2);`."""


def args(rng):
    arg = rng.choice(["obj"] * 8 + ["kind", "sel", "var_a1", "if", "scale"])
    decl_obj = rng.choice([f"    void *{arg};"] * 5 + [f"    s32 {arg};", f"    u8 *{arg};", f"    const void *{arg};", f"    unsigned int {arg};", "", f"    s32 *{arg}, z;"])
    params = rng.choice(["s32 kind, s32 sel, u16 idx, u16 x, u16 y", f"s32 kind, void *{arg}, u16 idx", f"s32 sel, struct S *{arg}", f"u8 {arg}, s32 sel, u16 idx, u16 x, u16 y"])
    n = rng.choice([2, 3, 3, 4])
    label = rng.choice(["join"] * 6 + ["case", "done"])
    arms = []
    for k in range(n):
        body = rng.choice(["scale = idx * 4;\n                var_a1 = table_a[scale];\n                var_a2 = table_b[scale];\n                ",
                           "var_a1 = table_a[1];\n                var_a2 = table_b[1];\n                ", "var_a2 = 3;\n                ", "", "x = 1;\n                "])
        jump = rng.choice([f"goto {label};"] * 6 + ["break;", f"goto direct;", "return;"])
        arms.append(f"            case {k}:\n                {body}{jump}\n")
    cond_goto = ""
    if rng.random() < .15:
        cond_goto = f"        if (sel) goto {label};\n"
    call = rng.choice([f"{label}:\n        apply({arg}, var_a1, var_a2);"] * 5 +
                      [f"{label}: apply({arg}, var_a1, var_a2);", f"{label}:\n        apply({arg}, var_a2);", f"{label}:\n        apply(var_a1, {arg});", f"{label}::\n        apply({arg}, var_a1);"])
    pre_label = rng.choice(["        direct:\n        var_a1 = x;\n        var_a2 = y & 0xFFFF;\n"] * 4 + ["        var_a1 = x;\n", "        var_a2 = y;\n        else_x();\n", ""])
    prefix = rng.choice(["        "] * 5 + ["        if (sel) "])
    shape = rng.choice(["if", "if", "flat"])
    if shape == "if":
        body = (f"    if (sel & 1)\n    {{\n        switch (idx)\n        {{\n{''.join(arms)}        }}\n{cond_goto}    }}\n    else\n    {{\n{pre_label}        {call}\n    }}\n")
    else:
        body = f"    switch (idx)\n    {{\n{''.join(arms)}    }}\n{pre_label}    {call}\n"
    obj_set = rng.choice([f"    {arg} = spawn(kind);\n"] * 4 + [""])
    extra_decl = "    s32 scale;\n    s32 var_a1;\n    s32 var_a2;\n"
    src = (f"void apply(void *obj, s32 a, s32 b);\nextern s16 table_a[];\nextern s16 table_b[];\n\nvoid *build({params})\n{{\n{extra_decl}{decl_obj}\n\n{obj_set}{body}    return {arg};\n}}\n")
    if rng.random() < .05:
        src = src.replace("join_arg", "x") + "\n#define join_arg 1\n"
    if rng.random() < .03:
        src = src.replace("build(", "build2(").replace("{\n    s32 scale", "{\n    s32 join_arg;\n    s32 scale", 1)
    if rng.random() < .3:
        src = src.rstrip("\n")
    return [src, rng.choice(["build"] * 30 + ["z"])]


FUNCTIONS = {"goto_join_argument_copy.variants": args}
