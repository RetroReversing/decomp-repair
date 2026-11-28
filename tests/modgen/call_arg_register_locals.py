"""Generators for call_arg_register_locals (tests/module_diff.py): m2c's register-named locals around a call."""


def args(rng):
    kind = rng.choice(["var", "var", "temp"])
    other = "temp" if kind == "var" else "var"
    v = f"{kind}_a3"
    sib = f"{other}_a3"
    t = rng.choice(["temp_a0", "temp_a0", "var_a0", v])
    decls = []
    for n in [t, sib, "temp_a1", "temp_a2", "var_a1", "var_a2", v]:
        if rng.random() < .85 and n not in decls:
            decls.append(n)
    decl_text = "".join(f"  {rng.choice(['s32', 'int', 'u32'])} {n};\n" for n in decls)
    if rng.random() < .1:
        decl_text = decl_text.replace(";", " ;", 1)
    factor = rng.choice(["4", "4", "0x4", "8"])
    reg = rng.choice(["3", "3", "3", "2"])
    scale = f"    {t} = {kind}_a{reg} * {factor};"
    sums = [f"p{k} + {t}" if rng.random() < .93 else f"p{k} + other" for k in (1, 2, 3)]
    wrap = rng.choice(["{}", "({})", "( {} )"])
    sums = [wrap.format(s) if i < 2 else s for i, s in enumerate(sums)]
    callee = rng.choice(["callback", "callback", "if"])
    call = f"    {callee}(s, {', '.join(sums)});"
    if rng.random() < .1:
        call = call.replace(", " + sums[2], "")
    extra = rng.choice(["", "", f"    {t} = 0;\n", f"    use({sib});\n", "    use(temp_a1);\n"])
    inner = f"{scale}\n{call}\n{extra}"
    head = rng.choice(["  while (n--)\n  {\n", "  {\n", "  for (;;)\n  {\n"])
    pre = f"  {sib} = 1;\n" if rng.random() < .5 else ""
    src = "void handler(void *s, s32 n)\n{\n" + decl_text + pre + head + inner + "  }\n" + (f"  {sib} = 2;\n" if rng.random() < .5 else "") + "}\n"
    return [src, rng.choice(["handler"] * 20 + ["nope"])]


FUNCTIONS = {"call_arg_register_locals.variants": args}
