"""Generators for stack_value_run_array (tests/module_diff.py)."""

NAMES = ["menu", "func_80005000", "draw"]
TYPES = [("u8", 1, "sb"), ("s8", 1, "sb"), ("u16", 2, "sh"), ("s16", 2, "sh"),
         ("u32", 4, "sw"), ("s32", 4, "sw"), ("f32", 4, "swc1")]


def args(rng):
    name = rng.choice(NAMES)
    fn = name if rng.random() < 0.93 else "other"
    kind, width, op = rng.choice(TYPES)
    base = rng.choice([0x8, 0x20, 0x88, 0x90])
    count = rng.randint(2, 4)
    slots = [base + i * width for i in range(count)]
    if rng.random() < 0.15 and count > 2:
        slots[-1] += width
    decls = []
    stmts = []
    asm_lines = []
    for idx, sl in enumerate(slots):
        indent = rng.choice(["    ", "\t"])
        hex_name = f"0{sl:X}" if (sl < 16 and rng.random() < 0.3) else f"{sl:X}"
        cmt = " /* slot */" if rng.random() < 0.25 else ""
        decls.append(f"{indent}{kind} sp{hex_name};{cmt}")
        if rng.random() < 0.04:
            decls.append(f"{indent}if (x) {{\n{indent}    {kind} sp{hex_name};\n{indent}}}")
        canon = f"sp{sl:X}"
        stmts.append(f"    {canon} = {idx};")
        stmts.append(f"    g((s32) {canon});")
        if rng.random() < 0.9:
            off_str = rng.choice([f"0x{sl:x}", f"0X{sl:X}", str(sl)])
            if rng.random() < 0.03:
                off_str = rng.choice(["010", "\u0660\u0661", "\u0660\u0660"])
            asm_lines.append(f"    {op} $v0, {off_str}($sp)")
    if rng.random() < 0.03:
        decls.append("    u8 spFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF;")
    disq = rng.choice(["", "", "", "", f"    take(&sp{slots[0]:X});", f"    x = sp{slots[0]:X}[0];",
                       f"    x = sp{slots[0]:X}.f;"])
    if disq:
        stmts.append(disq)
    src = f"void {fn}(void) {{\n" + "\n".join(decls) + "\n\n" + "\n".join(stmts) + "\n}\n"
    r = rng.random()
    if r < 0.12:
        return [src, name]
    if r < 0.18:
        return [src, name, None]
    if r < 0.24:
        return [src, name, ""]
    return [src, name, "\n".join(asm_lines) + "\n"]


FUNCTIONS = {"stack_value_run_array.variants": args}
