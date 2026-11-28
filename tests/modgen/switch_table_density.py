"""Generators for switch_table_density (tests/module_diff.py)."""

NAMES = ["dispatch", "func_80010000", "sw"]


def args(rng):
    name = rng.choice(NAMES)
    fn = name if rng.random() < 0.93 else "other"
    hexed = rng.random() < 0.4
    fmt_num = lambda v: (f"-0x{-v:x}" if v < 0 else f"0x{v:x}") if hexed and not (-10 < v < 10) else str(v)
    low = rng.choice([-4, 0, 1, 2])
    vals = sorted({low, low + 2, low + 3, low + 20, low + 45, low + 80})
    cases = []
    for i, v in enumerate(vals):
        lbl = fmt_num(v)
        if i == 1 and rng.random() < 0.04:
            lbl = rng.choice(["010", "\u0660\u0661", "00"])
        cases.append(f"    case {lbl}: f{i}(); break;")
    if rng.random() < 0.1:
        cases.append("    case BAD: f9(); break;")
    has_default = rng.random() < 0.5
    if has_default:
        cases.append("    default: fd(); break;")
    elif rng.random() < 0.3:
        cases[-1] = cases[-1].replace(" break;", "")
    n_sw = 2 if rng.random() < 0.25 else 1
    sw_body = "\n".join(cases)
    switches = "\n".join(f"    switch (k) {{\n{sw_body}\n    }}" for _ in range(n_sw))
    if rng.random() < 0.1:
        switches = switches.replace("default:", "switch (m) { case 1: x(); break; }\n    default:", 1)
    src = f"void {fn}(s32 k, s32 m) {{\n{switches}\n}}\n"

    span = rng.choice([101, 120, 5, 9000, -1, 0])
    cnt_str = f"0x{span:x}" if span >= 0 and rng.random() < 0.5 else str(span)
    if rng.random() < 0.04:
        cnt_str = rng.choice(["010", "\u0660\u0661"])
    bias = -low
    jr = "jr $ra" if rng.random() < 0.12 else "jr $v0"
    asm = f"    addiu $v1, $v0, {bias}\n    sltiu $v0, $v1, {cnt_str}\n    beqz $v0, .L1\n    {jr}\n"
    if rng.random() < 0.1:
        asm = None
    elif rng.random() < 0.1:
        asm = ""
    return [src, name, asm]


FUNCTIONS = {"switch_table_density.variants": args}
