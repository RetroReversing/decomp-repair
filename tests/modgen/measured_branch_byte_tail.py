"""Generators for measured_branch_byte_tail: an if/else chain with a shared byte store tail and the addiu/sb/j rows."""
NAMES = ["func_80001234", "setmode"]
PERTURB = ["tail", "other", "obj", "off", "volatile", "macro", "samevals", "three", "extra", "nowitness", "nocand", "sbmiss", "hex"]


def source(rng, name, p):
    obj = "p"
    tobj = "q" if p == "obj" else "p"
    tail = {"tail": "7", "hex": "0x9"}.get(p, "9")
    other = "3"
    off = "5"
    toff = "6" if p == "off" else "5"
    typ = "s8" if rng.random() < .5 else "u8"
    kw = "volatile " if p == "volatile" else ""
    macro = "#define p other\n" if p == "macro" else ""
    extra = "            x = 1;\n" if p == "extra" else ""
    arm2 = "M2C_FIELD(p, u8 *, 4) = 2;"
    if p == "three":
        chain = (f"    if (a == 0) {{\n        M2C_FIELD(p, {typ} *, {off}) = {other};\n    }} else if (a == 1) {{\n        {arm2}\n    }} else {{\n        {arm2}\n    }}\n")
    else:
        chain = (f"    if (a == 0) {{\n        M2C_FIELD(p, {typ} *, {off}) = {other};\n{extra}    }} else {{\n        {arm2}\n    }}\n")
    return f"{macro}void {name}({kw}void *p) {{\n{chain}    M2C_FIELD({tobj}, {typ} *, {toff}) = {tail};\n}}\n"


def rows(rng, p):
    tail = {"tail": 7}.get(p, 9)
    other = 4 if p == "other" else 3
    if p == "samevals":
        tail = other
    toff = 6 if p == "off" else 5
    left = [f"addiu $v0, $zero, {other}", "sb $v0, 5($a0)", "j 0x80001040", f"addiu $v0, $zero, {tail}", f"sb $v0, {toff if p != 'sbmiss' else 8}($a0)"]
    if p == "nowitness":
        left[1] = "sb $v1, 5($a0)"
    right = ["beqz $a1, 0x20", "j 0x80001050", f"addiu $v0, $zero, {other if p != 'nocand' else 1}", f"sb $v0, {toff}($a0)", "nop"]
    n = max(len(left), len(right))
    return [(rng.choice(["r", " "]), left[i] if i < len(left) else "", right[i] if i < len(right) else "") for i in range(n)]


def args(rng):
    name = rng.choice(NAMES)
    p = rng.choice(PERTURB + [None] * 14)
    return [source(rng, name, p), name if rng.random() < .97 else "zz", "", rows(rng, p)]


FUNCTIONS = {"measured_branch_byte_tail.variants": args}
