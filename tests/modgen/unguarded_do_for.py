"""Generators for unguarded_do_for (tests/module_diff.py)."""
from . import common

NAMES = ["f", "func_8000E000", "load_rows"]


def _loop_block(rng, idx, bound, step_form, line_step=True, use_form="paren", mode="ok"):
    init = f"    {idx} = 0" + ("u" if rng.random() < 0.3 else "") + ";\n"
    if mode == "no_init":
        init = ""
    between = ""
    if mode == "between_bad":
        between = rng.choice([
            f"    use({idx});\n",
            "    { int k = 0; }\n",
            "    if (c) x = 1;\n",
            "lbl:\n",
        ])
    step_str = {
        "peq": f"{idx} += 1;",
        "pequ": f"{idx} += 1u;",
        "post": f"{idx}++;",
        "pre": f"++{idx};",
        "add": f"{idx} = {idx} + 1;",
    }[step_form]
    body = [f"        t = rows[{idx}].a;"]
    if mode == "continue_body":
        body.append("        continue;")
    if mode == "goto_body":
        body.append("        goto done;")
    if mode == "extra_write":
        body.append(f"        {idx} = 3;")
    if mode == "nested_step":
        body.append(f"        if (t) {{ {step_str} }}")
    elif mode == "unbraced_step":
        body.append(f"        if (t)\n            {step_str}")
    elif mode != "zero_step":
        if line_step:
            body.append(f"        {step_str}")
        else:
            body[-1] = f"        t = rows[{idx}].a; {step_str}"
    if mode == "bare_read":
        body.append(f"        use({idx});")
    else:
        if use_form == "paren":
            body.append(f"        use(({idx} - 1));")
        else:
            body.append(f"        use(rows[{idx} - 1].b);")
    if mode == "unclosed_do":
        return f"{init}    do {{\n" + "\n".join(body) + "\n"
    return f"{init}{between}    do {{\n" + "\n".join(body) + f"\n    }} while ({idx} < {bound});\n"


def source(rng, name):
    if rng.random() < 0.04:
        return common.c_text(rng, 20)
    if rng.random() < 0.05:
        return f"INCLUDE_ASM(\"asm/nonmatchings/foo\", {name});\n"
    if rng.random() < 0.14:
        blocks = [
            _loop_block(rng, f"i{k}", str(k + 2), rng.choice(["peq", "post", "pre", "add"]))
            for k in range(7)
        ]
        return f"/* é */\nvoid {name}(int c, int t) {{\n" + "".join(blocks) + "}\n"
    if rng.random() < 0.10:
        return (
            "/* é */\n"
            f"void {name}(int t) {{\n"
            "    int i; int j;\n"
            "    i = 0;\n"
            "    do {\n"
            "        i++;\n"
            "        j = 0;\n"
            "        do {\n"
            "            j++;\n"
            "            use(rows[j - 1]);\n"
            "        } while (j < 4);\n"
            "    } while (i < 3);\n"
            "}\n"
        )
    bound = rng.choice([
        "10", "0x10", "163U", "0", "0x0", "000u", "010", "010u",
        "٠", "٠٠", "٠٢", "١٠", "0٢",
        "1" + ("0" * 50), "9" * 4305,
    ])
    step_form = rng.choice(["peq", "pequ", "post", "pre", "add"])
    use_form = rng.choice(["paren", "index"])
    line_step = rng.random() < 0.75
    mode = rng.choice(["ok"] * 8 + [
        "no_init", "between_bad", "continue_body", "goto_body",
        "nested_step", "unbraced_step", "zero_step", "extra_write",
        "bare_read", "unclosed_do",
    ])
    blk = _loop_block(rng, "i", bound, step_form, line_step, use_form, mode)
    if mode == "unclosed_do":
        return f"/* é */\nvoid {name}(int c, int t) {{\n    int i;\n{blk}"
    blk2 = _loop_block(rng, "k", "5", "post") if mode == "ok" and rng.random() < 0.35 else ""
    return f"/* é */\nvoid {name}(int c, int t) {{\n    int i; int k;\n{blk}{blk2}}}\n"


def args(rng):
    name = rng.choice(NAMES)
    fn = name if rng.random() < 0.92 else "other"
    return [source(rng, fn), name]


FUNCTIONS = {"unguarded_do_for.variants": args}
