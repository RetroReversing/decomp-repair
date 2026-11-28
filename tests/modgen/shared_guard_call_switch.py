"""Generators for shared_guard_call_switch: the m2c range-test + shared call shape (valid by default, one mutation at a time), its macro/typedef context and target assembly."""

MACRO = "#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))\n"
TYPES = "typedef unsigned char u8;\ntypedef signed int s32;\n"


def args(rng):
    name = rng.choice(["f"] * 12 + ["g"])
    low = rng.choice([0x28, 16, 3, 10])
    high = low + rng.choice([1, 2, 3, 4, 8, 9])
    floor = rng.choice([low, low - 1, 0, 1]) if low > 0 else 0
    key = rng.choice([0x11, 9, 0x20, 0x7]) if rng.random() < .95 else 0x100
    base, off = "p", rng.choice(["4", "0x8"])
    fld = f"M2C_FIELD({base}, u8 *, {off})"
    flds = [fld] * 4
    cast = rng.choice(["(s32) ", "(s32) ", "", "(s32)"])
    cond = f"({fld} == {key}) || (({cast}{fld} >= {floor}) && ({cast}{fld} < {high}) && ({cast}{fld} >= {low}))"
    if rng.random() < .06:
        cond = cond.replace(fld, f"M2C_FIELD({base}, u8 *, 5)", 1) if rng.random() < .5 else cond.replace(f"< {high}", f"< {high + 1}")
    v1, v2 = rng.choice([(0x1A, 0x19), (3, 0), (200, 1), (0x10, 0x20), (130, 1)])
    lab = rng.choice(["shared", "L"])
    gl = lab if rng.random() < .95 else "elsewhere"
    var = rng.choice(["arg", "v"])
    call = rng.choice([f"use(p, {var});", f"use({var}, 1);", f"use(p, 2);", f"go({var});"])
    decl = rng.choice([f"    s32 {var};\n"] * 8 + [f"    int {var};\n", f"    M2C_UNK {var};\n", ""])
    guard = rng.choice(["condition(p)", "arg1", "q != 0"])
    tail = rng.choice(["    next(p);\n"] * 8 + ["", "    goto shared;\n    next(p);\n", "    else { next(p); }\n"])
    body = (f"{decl}    if ({cond}) {{\n        {var} = {v1};\n        goto {gl};\n    }}\n    {var} = {v2};\n"
            f"    if ({guard}) {{\n{lab}:\n        {call}\n    }}\n{tail}")
    qual = rng.choice(["void *p"] * 12 + ["volatile void *p"])
    src = f"void {name}({qual}) {{\n{body}}}\n"
    ctx = MACRO + TYPES
    k = rng.random()
    if k < .03:
        ctx += "typedef s32 M2C_UNK;\n"
    elif k < .05:
        ctx += "#define " + var + " 1\n"
    elif k < .07:
        ctx = ctx.replace("unsigned char", "volatile unsigned char")
    elif k < .09:
        ctx = ctx.replace(MACRO, "")
    elif k < .11:
        ctx = MACRO + MACRO.replace("M2C_FIELD", "M2C_FIELD") + TYPES
    if "M2C_UNK" in decl and rng.random() < .8:
        ctx += "typedef s32 M2C_UNK;\n"
    header = ""
    if rng.random() < .5:
        src = ctx + src
    else:
        header = ctx
    wanted = [floor, high, low] if rng.random() < .9 else [floor, high]
    asm_lines = [f"/* 1 */ slti $v0, $v1, {x}" for x in wanted + [7, key][: rng.randint(0, 2)]]
    if rng.random() < .9:
        asm_lines.append("/* 9 */ beq $v1, $v0, .Lcall")
    asm = "\n".join(asm_lines)
    if rng.random() < .05:
        asm = None
    return [src, name if rng.random() < .95 else "h", asm] + ([header] if header or rng.random() < .5 else [])


FUNCTIONS = {"shared_guard_call_switch.variants": args}
