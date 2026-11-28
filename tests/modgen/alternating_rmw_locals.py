"""Generators for alternating_rmw_locals: stage runs of typed memory RMW lines through two locals."""
from . import common


def args(rng):
    name = rng.choice(["particle_step", "func_80030000", "missing"])
    if rng.random() < 0.04:
        return [common.c_text(rng, 20), name]
    if rng.random() < 0.02:
        return [None, name]

    fields = [
        ("u8", "M2C_FIELD(p, u8 *, 0x10)"),
        ("u16", "M2C_FIELD(p, u16 *, 0x12)"),
        ("s32", "*(s32 *)(p + 0x14)"),
        ("s16", "*((s16 *)(p + 0x18))"),
        ("u8", "*(u8 *)(p + 0x1A)"),
        ("u32", "*(u32 *)(p + 0x1C)"),
    ]
    run_len = rng.choice([0, 2, 3, 4, 5, 6])
    lines = []
    used_sequence = []
    for i in range(run_len):
        tp, lv = fields[i % len(fields)]
        if i > 0 and rng.random() < 0.1:
            tp, lv = used_sequence[-1]
        used_sequence.append((tp, lv))
        indent = rng.choice(["    ", "\t"])
        form = rng.randrange(7)
        if form == 0:
            lines.append(f"{indent}++{lv};")
        elif form == 1:
            lines.append(f"{indent}{lv}--;")
        elif form == 2:
            lines.append(f"{indent}{lv} += 1;")
        elif form == 3:
            lines.append(f"{indent}{lv} -= 0x10U;")
        elif form == 4:
            lines.append(f"{indent}{lv} |= 1;")
        elif form == 5:
            lines.append(f"{indent}{lv} = ({tp}) ((u32){lv} + 2);")
        else:
            lines.append(f"{indent}{lv} = ({tp}) ({lv} ^ 3);")
        if rng.random() < 0.15:
            lines.append(f"{indent}/* comment */")
        elif rng.random() < 0.1:
            lines.append(f"{indent}other_call();")

    if rng.random() < 0.1:
        lines.append("    *(*(u16 **)(p + 0x20)) += 1;")
        lines.append("    *(u8 *)(p + 0x22) = (u8) + 1;")

    tail = ""
    if used_sequence and rng.random() < 0.7:
        tp, lv = rng.choice(used_sequence)
        cmp_mode = rng.randrange(5)
        if cmp_mode == 0:
            tail = f"    if (({tp}){lv} < 8) {{ return; }}"
        elif cmp_mode == 1:
            tail = f"    if (\n        (u32){lv} < 0x10U\n    ) {{ return; }}"
        elif cmp_mode == 2:
            tail = f"    if ({lv} < 8 && flag) {{ return; }}"
        elif cmp_mode == 3:
            tail = f"    if ({lv} < 8"
        else:
            tail = f"    if ({lv} != 0) {{ return; }}"

    pre = "    s32 rmw_first;\n" if rng.random() < 0.08 else ""
    fn_name = "particle_step" if name == "missing" else name
    src = f"void {fn_name}(u8 *p, s32 flag) {{\n{pre}" + "\n".join(lines) + f"\n{tail}\n}}\n"
    return [src, name]


FUNCTIONS = {"alternating_rmw_locals.variants": args}
