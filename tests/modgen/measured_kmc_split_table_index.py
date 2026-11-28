"""Generators for measured_kmc_split_table_index: the draft with `index = value & 0xFF` ahead of a guard, and the 28 rows of the measurement.
Mostly the good shape with at most one perturbation, so both the rewrite and each guard that refuses it are reached."""
NAMES = ["f", "func_80001234"]
PERTURB = ["decl", "value", "index", "mask", "second", "cond", "final", "ret", "rows", "andi", "addu", "hi", "nop", "volatile", "twice"]


def source(rng, name, p):
    decl = {"decl": "extern s32 selector;", "volatile": "extern volatile s16 selector;"}.get(p, "extern s16 selector;")
    value_decl = "    s32 value;\n" if p == "value" else "    u8 value;\n"
    index_decl = "    int index;\n" if p == "index" else "    s32 index;\n"
    mask = "& 15" if p == "mask" else "& 7"
    first, second = ("first", "first") if p == "second" else ("first", "second")
    cond = "selector++ == 1" if p == "cond" else "selector == 1"
    final = "255" if p == "final" else "0xFF"
    ret = "" if p == "ret" else "    return result;\n"
    body = (f"{value_decl}    u8 result;\n{index_decl}    value = arg {mask};\n    index = value & {final};\n    if ({cond}) {{\n        result = *({first} + index);\n"
            f"    }} else {{\n        result = *({second} + index);\n    }}\n{ret}")
    if p == "twice":
        body = body.replace("    value = arg", "    value = arg & 7;\n    value = arg", 1)
    pre = "" if p == "decl" and rng.random() < .5 else decl + "\n"
    return f"{pre}s32 {name}(u8 arg) {{\n{body}}}\n"


def rows(rng, p):
    out = [(" ", "nop", "nop")] * (22 if p == "nop" else 23)
    out = out + [(" ", "lui $a0, %hi(selector)", "lui $a0, %hi(selector)"), (" ", "lui $a1, %hi(first)", "lui $a1, %hi(first)"),
                 (" ", "lui $a1, %hi(other)" if p == "hi" else "lui $a1, %hi(second)", "lui $a1, %hi(second)")]
    out.append(("r", "andi $v0, $a0, 15" if p == "andi" else rng.choice(["andi $v0, $a0, 255", "andi $v0, $a0, 0xff", "andi $v0,  $a0, 255"]), "andi $a0, $a0, 255"))
    out.append(("r", "addu $a1, $a1, $v0", "addu $a1, $a1, $a2" if p == "addu" else "addu $a1, $a1, $a0"))
    return out[:27] if p == "rows" else out


def args(rng):
    name = rng.choice(NAMES)
    p = rng.choice(PERTURB + [None] * 8)
    return [source(rng, name if rng.random() < .97 else "other", p), name, "", rows(rng, p)]


FUNCTIONS = {"measured_kmc_split_table_index.variants": args}
