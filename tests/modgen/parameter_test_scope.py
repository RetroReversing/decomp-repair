"""Generators for parameter_test_scope (tests/module_diff.py): functions whose parameters are tested by an early `if`, with
conditions of every shape the repair accepts or refuses (calls, `&&`, `?:`, `!= 0`, parenthesised, `else if`)."""

PARAMS = ["s32 arg0", "u32 arg1", "s32 arg2", "int arg3", "u8 *arg4", "void", "s32 arg5[]", "s32"]
CONDS = ["(arg1 << 0x18) != 0", "arg0 == 0", "arg0", "(arg0 & 1)", "((arg1 >> 3))", "arg0 && arg2", "arg0 ? 1 : 0", "foo(arg0) != 0",
         "sizeof(arg0) == 4", "arg2 != 0 || arg0", "(arg1 << 0x18) == 0", "(arg0)", "arg0 + arg2 > 3", "x == 0", "!arg0", "arg0 == 1",
         "arg0,\n arg1", "(u8)arg3 != 0", "arg0 != 0 "]


def args(rng):
    name = rng.choice(["f"] * 9 + ["Foo::bar"])
    n = rng.randint(1, 5)
    params = ", ".join(rng.choice(PARAMS) for _ in range(n)) if rng.random() < .3 else \
        ", ".join(f"{rng.choice(['s32', 'u32', 'int'])} arg{i}" for i in range(n))
    stmts = []
    for _ in range(rng.randint(1, 4)):
        c = rng.choice(CONDS)
        ind = rng.choice(["    ", "\t", "", "  "])
        k = rng.random()
        if k < .6:
            stmts.append(f"{ind}if ({c}) {{\n{ind}    x = 1;\n{ind}}}")
        elif k < .75:
            stmts.append(f"{ind}if (x) {{ y = 2; }} else if ({c}) {{ y = 3; }}")
        elif k < .85:
            stmts.append(f"{ind}x = arg0 + arg1;")
        else:
            stmts.append(f"{ind}switch (arg0) {{ case 1: break; }}")
    pre = rng.choice(["", "    s32 arg0_flag;\n", "    int x;\n    int y;\n"])
    src = f"void {name}({params})\n{{\n{pre}" + "\n".join(stmts) + "\n}\n"
    if rng.random() < .05:
        src = "#define K 1\n" + src
    return [src, name if rng.random() < .95 else "g"]


FUNCTIONS = {"parameter_test_scope.variants": args}
