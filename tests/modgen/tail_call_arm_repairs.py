"""Generators for tail_call_arm_repairs (tests/module_diff.py): an if/else chain whose arms each end in `v = value;` followed by one call using `v`,
with the refusals (a single store, a store that is not last in its arm, a second use, an undeclared variable)."""
NAME = "func_80001234"


def variants(rng):
    v = rng.choice(["v", "temp_a1", "p"])
    arms = rng.choice([2, 2, 3, 4])
    ind = rng.choice(["    ", "  ", "\t"])
    lines = [f"{ind}{rng.choice(['void *', 's32 ', 'u8 * '])}{v};\n"] if rng.random() < .93 else []
    chain = ""
    for k in range(arms):
        head = f"if (a{k})" if k == 0 else (f"else if (a{k})" if k < arms - 1 else "else")
        store = f"{v} = &D_{k};" if rng.random() < .94 else f"{v} == 1;"
        tail = f"\n{ind}    use({v});" if rng.random() < .05 else ""
        first = f"{ind}    g({k});\n" if rng.random() < .85 else ""
        chain += f"{ind if k == 0 else ''}{head if k == 0 else '} ' + head} {{\n{first}{ind}    {store}{tail}\n{ind}"
    chain += "}\n"
    call = rng.choice([f"h(&D_0, {v}, 0x3840)", f"h({v})", f"h(x, {v}, {v})", f"h(1, 2)", f"h(&{v}, 1)"])
    after = rng.choice(["", "", f"{ind}use({v});\n"]) if rng.random() < .15 else ""
    src = f"void {NAME}(void) {{\n{''.join(lines)}{chain}{ind}{call};\n{after}}}\n"
    if rng.random() < .05:
        src = "int z;\n" + src + "void other(void) { }\n"
    return [src, NAME if rng.random() < .96 else "other"]


FUNCTIONS = {"tail_call_arm_repairs.variants": variants}
