"""Generators for measured_halfword_stores (tests/module_diff.py): `void f(void *arg)` sharing a literal across a guarded exit between three halfword
stores, the 27 target rows plus the candidate's `addiu $a1, $zero, value` row, and a symbol -> address table (WRAPPERS passes its `.get`)."""
from decomprepair.measured_halfword_stores import variants as _variants

from .wave3_m_common import NAME


def args(rng):
    gate, state, owner, dest, arg, var = "D_80100000", "D_80100100", "gOwner", "gDest", rng.choice(["arg", "p"]), "temp"
    d1, d2, d3 = "D_80100200", "D_80100202", "D_80100204"
    mode, status, value = rng.choice([(1, 8, 5), (2, 4, 7)])
    one, two, three = rng.choice([(0, 4, 8), (4, 8, 12)])
    stateoff = rng.choice([4, 8])
    o1, o2, o3 = 0, 2, 4
    owner_a, dest_a = 0x80101000, 0x80100200
    resolve = {gate: 0x80100000, owner: owner_a, state: owner_a + stateoff, dest: dest_a, d1: dest_a + o1, d2: dest_a + o2, d3: dest_a + o3}
    st = f"M2C_FIELD(M2C_FIELD(&{owner}, void **, {stateoff}), u16 *, {status})"
    if rng.random() < .08:
        resolve[rng.choice([state, d1, d2, d3, owner, dest])] += 4
    if rng.random() < .04:
        resolve.pop(rng.choice(list(resolve)))
    src = (f"void {NAME}(void *{arg}) {{\n    s32 {var};\n\n    if (({gate} == {mode}) && ({var} = {value}, ({st} == {gate}))) {{\n"
           f"        M2C_FIELD(&{dest}, s16 *, {o1}) = {value};\n        M2C_FIELD(&{dest}, s16 *, {o2}) = {value};\n    }} else {{\n"
           f"        M2C_FIELD(&{dest}, s16 *, {o1}) = (s16) M2C_FIELD({arg}, s32 *, {one});\n        M2C_FIELD(&{dest}, s16 *, {o2}) = (s16) M2C_FIELD({arg}, s32 *, {two});\n"
           f"        {var} = M2C_FIELD({arg}, s32 *, {three});\n    }}\n    M2C_FIELD(&{dest}, s16 *, {o3}) = (s16) {var};\n}}" + rng.choice(["", "\n"]))
    r = rng.random()
    if r < .05:
        src = src.replace(f"= {value};", f"= {value + 1};", 1)
    elif r < .08:
        src = src.replace("void *", "void * ", 1)
    nm = NAME
    left = [f"lui $v1, %hi({gate})", f"lw $v1, %lo({gate})($v1)", f"addiu $v0, $zero, {mode}", "bne $v1, $v0, 64", "nop", f"lui $v0, %hi({state})",
            f"lw $v0, %lo({state})($v0)", f"lhu $v0, {status}($v0)", "bne $v0, $v1, 64", f"addiu $v0, $zero, {value}", f"lui $at, %hi({d1})", f"sh $v0, %lo({d1})($at)",
            f"lui $at, %hi({d2})", f"sh $v0, %lo({d2})($at)", f"j {nm}+92", "nop", f"lw $v0, {one}($a0)", f"lui $at, %hi({d1})", f"sh $v0, %lo({d1})($at)",
            f"lw $v0, {two}($a0)", f"lui $at, %hi({d2})", f"sh $v0, %lo({d2})($at)", f"lw $v0, {three}($a0)", f"lui $at, %hi({d3})", f"sh $v0, %lo({d3})($at)", "jr $ra", "nop"]
    if rng.random() < .05:
        left[2] = f"addiu $v0, $zero, {mode + 1}"
    if rng.random() < .04:
        left[14] = "j other+92"
    if rng.random() < .04:
        left.pop(rng.randrange(len(left)))
    rows = [[rng.choice([" ", " ", "<", ">"]), l, rng.choice([l, ""])] for l in left]
    rows.append(["+", "", f"addiu $a1, $zero, {value if rng.random() < .93 else value + 1}"])
    if rng.random() < .04:
        rows.pop()
    if rng.random() < .1:
        resolve = None
    return [src, nm if rng.random() < .97 else "g", rows, resolve]


def _run(source, name, rows, resolve):
    return _variants(source, name, rows, None if resolve is None else resolve.get)


FUNCTIONS = {"measured_halfword_stores.variants": args}
WRAPPERS = {"measured_halfword_stores.variants": _run}
