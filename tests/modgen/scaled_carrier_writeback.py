"""Generators for scaled_carrier_writeback.variants: `slot = ((v & N) * K) & M;` (or `(v * K)`, `(v) * K`, `<<`) with v a 32-bit parameter or local,
optionally after `v &= N;`, and a read of the result."""


def src(rng):
    v = rng.choice(["var", "row", "idx"])
    kind = rng.choice(["s32", "s32", "u32", "int", "unsigned int", "long", "signed", "s32", "u32", "int", "u16"])
    local = rng.random() < .6
    op = rng.choice(["*", "*", "*", "<<"])
    k = rng.choice(["6", "3", "2", "0x10", "4", "6U"] if op == "*" else ["1", "2", "3"])
    m = rng.choice(["0xFFFF", "0xFFFF", "0xFF", "0xFFFFU", "65535"])
    n = rng.choice(["0xFFFF", "0xFF", "255", "0x3FF"])
    operand = rng.choice([f"({v} & {n})", f"({v})", v, f"({v} & {n})", f"({v}  &  {n})"])
    expr = rng.choice([f"(({operand} {op} {k}) & {m})", f"(({operand} {op} {k}) & {m})", f"{operand} {op} {k}"])
    if expr.startswith("(("):
        site = f"({operand} {op} {k}) & {m}" if not operand.startswith("(") or True else expr
    else:
        site = expr
    lines = []
    if local and rng.random() < .6:
        lines.append(rng.choice([f"{v} = row;", f"{v} = 0;"]) if v != "row" else "")
    if rng.random() < .25:
        lines.append(rng.choice([f"if (({v} & 0xFFFF) >= 5U) {{\n        {v} = 4;\n    }}", f"{v} += 1;"]))
    if rng.random() < .5:
        lines.append(f"{v} &= {n};")
    lines.append(rng.choice([f"slot = {site};", f"slot = ({site});", f"slot = {site}", f"x = {site} + 1;", f"slot = {site};"]))
    tail = rng.choice(["return ((f32 *) obj)[slot];", "return slot;", "use(slot);", "return ((f32 *) obj)[slot];"] * 3 + [f"return ((f32 *) obj)[slot + {v}];"])
    if rng.random() < .05:
        lines.insert(1, rng.choice(["while (n) { n--; }", f"use({v});", "goto out;"]))
    decl_v = f"    {rng.choice([kind] * 7 + ['u16'])} {v};\n" if local else ""
    params = f"void *obj, s32 n" + ("" if local else f", {kind} {v}")
    decl_s = rng.choice(["    s32 slot;\n", "    s32 slot;\n", "    u16 slot;\n"])
    text = f"f32 look({params}) {{\n{decl_v}{decl_s}    s32 x;\n\n" + "".join(f"    {l}\n" for l in lines if l) + f"    {tail}\n}}\n"
    if rng.random() < .05:
        text = text.replace("{\n", "{\n    s32 %s_unscaled;\n" % v, 1)
    if rng.random() < .8:
        text = text.rstrip("\n")
    return text


def args(rng):
    return [src(rng), rng.choice(["look"] * 24 + ["nope"])]


FUNCTIONS = {"scaled_carrier_writeback.variants": args}
