"""Generators for relay_copy_fold (tests/module_diff.py): `v = e; w = v;` pairs among integer locals, varied."""
NAMES = ["f", "func_80001000"]
VARS = ["a", "b", "c", "var_s1", "temp_s2", "i"]


def variants(rng):
    name = rng.choice(NAMES)
    ind = rng.choice(["  ", "    "])
    v, w, x = rng.sample(VARS, 3)
    t = rng.choice(["s32", "int", "u16", "char", "unsigned int", "float"])
    e = rng.choice([f"limit & 0xFFFF", f"{x} + 1", f"{x} + 1", f"{x} * 3", f"limit & 0xFFFF", f"{x}", f"{w} + 2", f"g({x})", f"{x}++", "arg0 << 2", f"{x} == 3"])
    lines = [f"{ind}{t} {v};", f"{ind}{rng.choice(['s32', 'int'])} {w};", f"{ind}s32 {x};"]
    if rng.random() < .1:
        lines.append(f"{ind}s32 *p = &{v};")
    lines.append(f"{ind}{v} = {e};")
    lines.append(rng.choice(["", ind + "x = 1;\n", ""]) + f"{ind}{w} = {v};")
    for _ in range(rng.choice([0, 0, 0, 1, 2])):
        lines.append(rng.choice([f"{ind}{v} = 0;", f"{ind}{v} = 0;", f"{ind}{v} = 0;", f"{ind}use({v});", f"{ind}{w} = {v} + 1;", f"{ind}if ({v} == 1) {{ y = 2; }}",
                                 f"{ind}{v} = {v} + 1;", f"{ind}{x} = {w};", f"{ind}{w} = {v};", f"{ind}{v} = {x};\n{ind}{x} = {v};"]))
    if rng.random() < .05:
        lines.append(f"{ind}goto end;")
    source = f"void {name}(int arg0)\n{{\n" + "\n".join(lines) + "\n}\n"
    return [source, name if rng.random() < .97 else "zz"]


FUNCTIONS = {"relay_copy_fold.variants": variants}
