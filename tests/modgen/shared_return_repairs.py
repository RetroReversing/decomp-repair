"""Generators for shared_return_repairs (tests/module_diff.py): functions returning the same constant from several paths, the
global-guard leaf and its assembly, and the result-copy draft with its measured rows."""
from .common import mutate


def variants_args(rng):
    consts = rng.choice([["1", "1"], ["1", "0", "1"], ["0x10", "16", "16"], ["-1", "-1", "-1", "-1", "-1"], ["0", "0", "1", "1"], ["010", "010"], ["0x1F", "0X1f"], ["1"]])
    lines = []
    for i, c in enumerate(consts):
        lines.append(rng.choice([f"    if (a == {i}) {{\n        g({i});\n        return {c};\n    }}", f"    h({i});\n    return {c};", f"    if (a) return {c};"]))
    body = "\n".join(lines)
    if rng.random() < .15:
        body += "\n__shared_return_1:\n"
    src = f"s32 f(s32 a) {{\n{body}\n    return {rng.choice(consts)};\n}}\n"
    if rng.random() < .1:
        src += "s32 g(void) { return 1; return 1; }\n"
    return [mutate(rng, src, [("return", "return  "), ("{\n", "{ /* c */\n")], (0, 0, 0, 1)), rng.choice(["f"] * 12 + ["g", "h"])]


def _guard(rng):
    flag, value = rng.choice([("ready", "queue"), ("ready", "ready"), ("a_b", "c_d")])
    zero = rng.choice(["move $v0, $zero", "addu $v0, $zero, $zero", "move $v0, $v1"])
    asm = (f"lui $v1, %hi({flag})\nlw $v1, %lo({flag})($v1)\nbeqz $v1, .Ldone\n{zero}\nlui $v0, %hi({value})\nlw $v0, %lo({value})($v0)\n"
           f".Ldone:\njr $ra\nnop\n")
    if rng.random() < .1:
        asm = asm.replace("beqz", "bnez")
    if rng.random() < .3:
        asm = "glabel get_value\n" + asm + "endlabel get_value\n"
    res = rng.choice(["result", "result", "r", flag])
    ff = flag if rng.random() < .93 else "other"
    vv = value if rng.random() < .93 else "other2"
    src = (f"s32 get_value({rng.choice(['void', 'void', 'void', 's32 x'])}) {{\n    s32 {res};\n    {res} = 0;\n    if ({ff} != 0) {{\n        {res} = {vv};\n    }}\n    return {res};\n}}\n")
    return src, asm


def guard_rewrite(rng):
    src, asm = _guard(rng)
    return [src, rng.choice(["get_value"] * 12 + ["x"]), asm]


def guard_applies(rng):
    return [_guard(rng)[1]]


def _rows(rng):
    regs = ["$a0", "$s0", "$s1", "$v0", "$v1"]
    t1, c1, z = rng.sample(regs, 3)
    other = rng.choice(["$s2", "$a1", "$s1"])
    rows = [("o", "beqz $a0, 0x20", "beqz $a0, 0x20")] if rng.random() < .93 else [("o", "nop", "nop")]
    rows.append(("o", f"move {t1}, {other}" if rng.random() < .93 else f"move {t1}, $zero", f"move {c1}, $zero"))
    rows.append(("o", "nop", "nop"))
    rows.append(("o", f"move {t1}, {other}", f"move {c1}, {other}"))
    rows.append(("o", f"bnez {t1}, 0x30" if rng.random() < .93 else "bnez $a3, 0x30", f"bnez {c1}, 0x30"))
    if rng.random() < .1:
        rows = rows[1:]
    return rows


def result_args(rng):
    flag, result = rng.choice([("flag", "result"), ("f", "r"), ("flag", "flag")])
    ind = rng.choice(["    ", "  ", "\t"])
    decl = "".join(f"{ind}s32 {v};\n" for v in dict.fromkeys([flag, result]) if rng.random() < .96)
    label = rng.choice(["loop_5", "block_7"])
    goto = rng.choice([f"{ind}        goto {label};", f"{ind}        goto  {label};", f"{ind}        goto other;"])
    close_goto = rng.choice([f"\n{goto}\n{ind}    }}", f"\n{goto}\n{ind}    }}", f" {goto.strip()} }}"])
    src = (f"void f(void) {{\n{decl}{ind}{flag} = 0;\n{ind}if (p != NULL) {{\n{ind}    {result} = {flag};\n{ind}    if (M2C_FIELD(p, void **, 0x10) != NULL) {{\n"
           f"{ind}        work();{close_goto}\n{ind}}} else {{\n{label}:\n{ind}    {result} = {flag};\n{ind}}}\n{ind}if ({result} == 0) {{\n{ind}    done();\n{ind}}}\n}}\n")
    if rng.random() < .1:
        src = src.replace("{ind}", ind).replace(f"{result} = {flag};\n{ind}}}", f"{result} = {flag};{ind}}}", 1)
    return [src, rng.choice(["f"] * 12 + ["g"]), _rows(rng)]


FUNCTIONS = {"shared_return_repairs.variants": variants_args, "shared_return_repairs.rewrite_global_guard": guard_rewrite,
             "shared_return_repairs.global_guard_applies": guard_applies, "shared_return_repairs.result_copy_variants": result_args}
