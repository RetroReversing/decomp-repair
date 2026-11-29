"""Generators for address_after_call (tests/module_diff.py): the shapes of tests/test_address_after_call.py (a store of a call's value
at a global table's base plus a scaled index), composed and mutated."""
from . import common


def args(rng):
    sym = rng.choice(["D_800AC3D0", "TABLE", "gSlots"])
    amp = rng.random() < .2
    elt = rng.choice(["char", "s32", "u8", "unsigned short", "int"])
    header = (f"extern {elt} {sym};\n" if amp else f"extern {elt} {sym}[{rng.choice(['', '16', '4 * 4'])}];\n") + "s32 helper();\n"
    if rng.random() < .05:
        header = ""
    decls = [f"    {rng.choice(['void *', 'char *', 's32 *', 'u16 *', 'void *', 'char *', 'int'])}temp_s0;"]
    if rng.random() < .3:
        decls.append("    s32 index;")
    idx = rng.choice(["arg0", "arg0", "index", "arg0 + 1", "arg2", "arg0", "helper(arg0)", "x"] if rng.random() < .9 else ["x"])
    sc = rng.choice(["* 0x10", "<< 2", "* 4", "& 3"])
    addr = rng.choice([f"({idx} {sc}) + {'&' if amp else ''}{sym}", f"{'&' if amp else ''}{sym} + ({idx} {sc})", f"({idx} {sc}) + {sym}"])
    kind = rng.choice(["s32", "s32", "s32", "u8", "f32", "float"])
    mode = rng.choice(["inside", "inside", "before", "ptr", "idx"])
    right = rng.choice(["helper(arg1)"] * 6 + ["arg1 + 1", "helper(temp_s0)", "helper(index)"])
    if mode == "inside":
        lines = [f"M2C_FIELD((temp_s0 = {addr}), {kind} *, 0) = {right};", f"M2C_FIELD(temp_s0, {kind} *, 0xC) = arg2;"]
    elif mode == "before":
        lines = [f"temp_s0 = {addr};", f"M2C_FIELD(temp_s0, {kind} *, {rng.choice(['0', '4'])}) = {right};", "M2C_FIELD(temp_s0, s32 *, 0xC) = arg2;"]
    elif mode == "ptr":
        lines = [f"*(temp_s0 = {addr}) = {right};"] if rng.random() < .5 else [f"temp_s0 = {addr};", f"*temp_s0 = {right};"]
    else:
        lines = [f"temp_s0 = {addr};", f"temp_s0[{rng.randint(0, 3)}] = {right};"]
    if rng.random() < .2:
        lines = ["{ " + l + " }" for l in lines]
    body = "\n".join("    " + l for l in lines)
    extra = rng.choice(["", "", "    arg2 = arg2 + 1;\n", "    index = 0;\n"])
    src = f"s32 f(s32 arg0, s32 arg1, s32 arg2) {{\n" + "\n".join(decls) + "\n\n" + extra + body + "\n    return 1;\n}\n"
    if rng.random() < .8:
        src = header + src
        header = ""
    return [src, rng.choice(["f"] * 12 + ["g"]), header]


FUNCTIONS = {"address_after_call.variants": args}
