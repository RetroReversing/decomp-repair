"""Generators for loop_zero_call_argument (tests/module_diff.py)."""
from . import common

NAMES = ["f", "func_80008000", "emit"]


def source(rng, name):
    if rng.random() < 0.05:
        return common.c_text(rng, 20)
    if rng.random() < 0.12:
        many_args = ", ".join(str(k) for k in range(12))
        calls = "\n".join(
            f"        call{c}({many_args});\n        call{c}({many_args});"
            for c in range(4)
        )
        return (f"/* é */\nvoid {name}(int n) {{\n    s32 i;\n"
                f"    for (i = 0; i < n; i++) {{\n{calls}\n    }}\n}}\n")
    ty = rng.choice(["s32", "u32", "int", "signed int", "unsigned int", "u16"])
    n_args = rng.choice([6, 7, 8, 10, 12, 13])
    lit = rng.choice(["0", "010", "0x17", "0X7fffffff", "0x80000000", "99999999999999999999", "x"])
    pos = rng.randint(0, n_args - 1)
    call_args = [f"g({k}, 1)" if k == 0 else str(k + 1) for k in range(n_args)]
    call_args[pos] = lit
    arg_str = ", ".join(call_args)
    call_str = f"call({arg_str});"
    callee2 = "call" if rng.random() < 0.85 else "other"
    call_str2 = f"{callee2}({arg_str});"
    third = f"\n        call({arg_str});" if rng.random() < 0.1 else ""
    bad_call = "\n        bar(1, 2) + 0;" if rng.random() < 0.12 else ""
    sw = ""
    if rng.random() < 0.25:
        sw = "\n        switch (n) { case 0: break; default: break; }"
    elif rng.random() < 0.1:
        sw = "\n        case 0: break;"
    mut = rng.choice(["", "", "", "        i++;\n", "        save(&i);\n"])
    goto_bad = rng.random() < 0.1
    pre_loop = "    goto inside;\n" if goto_bad else ""
    lbl = "        inside:\n" if (goto_bad or rng.random() < 0.15) else ""
    tail = "" if rng.random() < 0.06 else "\n    }\n}\n"
    return (f"/* é */\nvoid {name}(int n) {{\n    {ty} i;\n{pre_loop}"
            f"    for (i = 0; i < n; i++) {{\n{lbl}{mut}"
            f"        if (ready()) {{ {call_str} return; }}\n"
            f"        {call_str2}{third}{bad_call}{sw}{tail}")


def args(rng):
    name = rng.choice(NAMES)
    fn = name if rng.random() < 0.92 else "other"
    a = [source(rng, fn), name]
    if rng.random() < 0.7:
        hdr = rng.choice([
            "", None, "/* __LINE__ */", "#define LINE __LINE__", "#define CNT __COUNTER__",
            "#define MUT() (i++)", "#define CALL() \\\n    call()", "/* é */",
        ])
        a.append(hdr)
    return a


FUNCTIONS = {"loop_zero_call_argument.variants": args}
