"""Generators for late_param_copy_drop (tests/module_diff.py): `obj = obj_in;` below reads of `obj`."""
from .common import mutate

READS = ["*(s32 *)((char *)(obj) + 0x34) += 1;", "next = *(s32 *)((char *)(obj) + 0x3C);",
         "*(s32 *)((char *)(obj) + 0x40) = next;", "x = obj->count;", "y = (s32)obj;", "use(obj);"]
BAD = ["obj = 0;", "obj++;", "p = &obj;", "*(s32 *)((char *)(obj_in) + 4) = 1;", "obj += 4;"]


def args(rng):
    ty = rng.choice(["void *", "s32 *", "s32", "u8 *", "const char *"])
    lines = [rng.choice(READS) for _ in range(rng.randint(0, 3))]
    if rng.random() < .1:
        lines.append(rng.choice(BAD))
    at = rng.randint(0, len(lines))
    if rng.random() < .8:
        lines.insert(at, "obj = obj_in;")
    if rng.random() < .15:
        lines.insert(rng.randint(0, len(lines)), "if (x) {")
        lines.append("}")
    decls = [f"{ty}obj;" if ty.endswith("*") else f"{ty} obj;", "s32 next;", "s32 x, y;"]
    if rng.random() < .2:
        decls[0] = "register " + decls[0]
    if rng.random() < .1:
        decls = decls[1:]
    body = "\n".join("    " + x for x in decls + lines)
    ptype = ty if rng.random() < .85 else "s32 "
    p = f"{ptype}obj_in" if ptype.endswith("*") else f"{ptype} obj_in"
    src = f"void func({p}) {{\n{body}\n}}\n"
    src = mutate(rng, src, [("obj_in", "obj"), ("    s32 next;\n", ""), ("{\n", "{\n#if 0\n#endif\n")], rounds=(0, 0, 0, 0, 1))
    return [src, rng.choice(["func"] * 30 + ["nope"]), rng.choice(["", "typedef int s32;"])]


FUNCTIONS = {"late_param_copy_drop.variants": args}
