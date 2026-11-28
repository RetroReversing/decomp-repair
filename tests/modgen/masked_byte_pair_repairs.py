"""Generators for masked_byte_pair_repairs (tests/module_diff.py): functions with u32 locals unpacked by shifts and masked with 0xFF, with and without a mask helper."""
NAME = "func_80001234"


def args(rng):
    names = rng.sample(["lo", "hi", "tmp", "a", "b"], rng.randint(1, 3))
    wide = lambda: rng.choice(["u32"] * 5 + ["s32", "int", "unsigned int", "u16", "unsigned  int"])
    mask = lambda: rng.choice(["0xFF"] * 4 + ["0xff", "255", "0x7F"])
    helper = rng.choice(["maskb", "low8"])
    pre = ""
    if rng.random() < .6:
        pre = rng.choice([
            f"u32 {helper}(u32 v) {{ return v & {mask()}; }}\n",
            f"s32 {helper}(s32 v) {{ return (s32)(v & 0xFF); }}\n",
            f"int {helper}( int  v ){{\n  return (v&255);\n}}\n",
            f"u32 {helper}(u32 v) {{ return v + 1; }}\n"])
    decls = "".join(f"    {wide()} {n};\n" for n in names)
    lines = []
    for n in names:
        if rng.random() < .85:
            lines.append(f"    {n} = " + rng.choice(["w >> 8", "w >> 24", "(w >> 8) & 1", "(u16)(w >> 4)", "w", "q>>2"]) + ";")
        if rng.random() < .8:
            lines.append(rng.choice([f"    if ({n} < ({n} & {mask()})) {{ x = 1; }}", f"    store((({n} & {mask()}) + r) << 8);", f"    y = ({n} & {mask()});", f"    z = {helper}({n});"]))
    if len(names) > 1:
        lines.append(f"    if ({names[0]} < ({names[1]} & {mask()})) {{")
        lines.append(f"        {wide()} t = {names[0]};")
        lines.append("    }")
        lines.append(f"    store((({names[1]} & {mask()}) + r) << 8);")
        lines.append(f"    w2 = {helper}({names[1]}) + {helper}({names[0]});")
    return [f"{pre}void {NAME}(u32 w, int r) {{\n{decls}" + "\n".join(lines) + "\n}\n", NAME if rng.random() < .96 else "zz"]


FUNCTIONS = {"masked_byte_pair_repairs.variants": args}
