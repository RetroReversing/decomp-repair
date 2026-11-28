"""Generators for stray_parameter_seed (tests/module_diff.py): m2c functions whose parameter only seeds a word local that a loop then sets."""
NAME = "func_80001234"


def args(rng):
    nparams = rng.choice([1, 2, 2, 3])
    params = [f"arg{i}" for i in range(nparams)]
    ptypes = [rng.choice(["s32", "u32", "s32", "void *", "u8 *", "int"]) for _ in params]
    sig = ", ".join(f"{t} {p}" if not t.endswith("*") else f"{t}{p}" for t, p in zip(ptypes, params))
    if rng.random() < .05:
        sig = rng.choice(["void", "", "s32 a, ...", "s32"])
    local = rng.choice(["var_a1", "var_v0", "i"])
    word = rng.choice(["s32"] * 6 + ["u32", "int", "unsigned int", "long", "u8", "s16"])
    seeded = rng.choice(params)
    lines = [f"    {word} {local};", f"    {word} other;"]
    if rng.random() < .3:
        lines.insert(0, f"    {word} {rng.choice(['pad','q'])};")
    seed = rng.choice([f"    {local} = {seeded};"] * 8 + [f"    if (c) {local} = {seeded};", f"  {local} = {seeded}; x = 1;", f"        {local} = ({word}){seeded};", f"    {local} = {seeded}"])
    lines.append(seed)
    lines.append(rng.choice(["    for (i = 0; i < 4; i++) {\n        if (i > 2) {\n            %s = i;\n        }\n    }" % local, f"    while (k) {{ {local} += 1; }}", f"    {local} == 3;", "    foo();"]))
    for p in params:
        if p != seeded and rng.random() < .25:
            lines.append(rng.choice([f"    use({p});", f"    {p} = 1;"]))
    if rng.random() < .1:
        lines.append(f"    use(&{local});")
    if rng.random() < .1:
        lines.insert(2, f"    foo({local});")
    if rng.random() < .05:
        lines.append('    __asm__("nop");')
    lines.append(f"    return {local} + 1;")
    if rng.random() < .1:
        lines.insert(2, "    if (x) {")
        lines.insert(3, seed)
        lines.insert(4, "    }")
    return [f"s32 {NAME}({sig}) {{\n" + "\n".join(lines) + "\n}\n", NAME if rng.random() < .97 else "zz"]


FUNCTIONS = {"stray_parameter_seed.variants": args}
