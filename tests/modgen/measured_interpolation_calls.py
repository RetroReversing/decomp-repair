"""Generators for measured_interpolation_calls (tests/module_diff.py): the staged signed-halfword interpolation, with the rows that show the
target keeping the first lookup in a saved register."""


def source(rng, low, call, idx, inp, mask, div, tweak):
    ret = f"return (s16) ({low} + ((({inp} & {mask}) * ({call}({idx} + 1) - {low})) / {div}));"
    pre = rng.choice([f"    {idx} = {inp} >> 8;\n", "", f"    {idx} = 1;\n", "    foo()\n"])
    decls = f"    s16 {low};\n    s32 {idx};\n"
    if tweak == 1:
        decls = decls.replace("s16", "s32", 1)
    elif tweak == 2:
        ret = ret.replace("/", "/ /* c */", 1)
    elif tweak == 3:
        pre += f"    use(&{idx});\n"
    elif tweak == 4:
        decls = "    volatile int v;\n" + decls
    elif tweak == 5:
        ret = ret.replace(f"{inp} &", f"{idx} &", 1)
    return f"s16 example(s32 {inp}) {{\n{decls}{pre}    {low} = {call}({idx});\n    {ret}\n}}\n"


def variants(rng):
    low, idx, inp = rng.sample(["low", "lo", "i", "idx", "x", "v"], 3)
    call = rng.choice(["lookup", "sin_table", "get"])
    mask = rng.choice(["0xFF", "255", "0xFFU", "0x1F"])
    div = rng.choice(["256", "0x100", "32"])
    tweak = rng.choice([0] * 14 + [1, 2, 3, 4, 5])
    src = source(rng, low, call, idx, inp, mask, div, tweak)
    reg = rng.choice(["$s0", "$s1", "$s7", "$s8", "$t0"])
    target = ["addiu $sp, $sp, -0x20", f"jal {call}", "nop", f"sll {reg}, $v0, 16", "sra $s0, $s0, 16", f"jal {call}", "nop", "subu $v0, $v0, $s0"]
    cand = [f"jal {call}", "nop", f"jal {call}", "nop", f"move {reg}, $v0", f"sll $v1, {reg}, 16"]
    r = rng.random()
    if r < .07:
        cand[4] = f"move $s5, $v0"
    elif r < .12:
        cand = cand[:3]
    elif r < .17:
        target[3] = f"sll {reg}, $v1, 16"
    elif r < .2:
        cand[5] = f"sll $v1, $s5, 8"
    elif r < .23:
        target.append(f"jal {call}")
    rows = [("r", t, "") for t in target] + [("r", "", c) for c in cand]
    if rng.random() < .2:
        rows = [("r", a, b) for (_, a, _), (_, _, b) in zip(rows[:len(target)] + [("r", "", "")] * 4, [("r", "", "")] * len(target) + rows[len(target):])]
        rows = [("r", t, "") for t in target] + [("r", "", c) for c in cand]
    if rng.random() < .1:
        rows = [(m, a.replace(" ", "  "), b) for m, a, b in rows]
    header = rng.choice([f"s16 {call}(s32 index);"] * 5 + [f"s16 {call}(s32);", f"s16 {call}();", f"s16 {call}(s32 i, s32 j);", "",
                         f"typedef volatile s32 s32;", f"#define {low} 1", f"#define {call}(x) 0", "int __repair_interp_first;"])
    if rng.random() < .1:
        src = header + "\n" + src
        header = ""
    return [src, rng.choice(["example"] * 9 + ["other"]), header, rows]


FUNCTIONS = {"measured_interpolation_calls.variants": variants}
