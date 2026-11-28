"""Generators for measured_branch_byte_stores (tests/module_diff.py): M2C_FIELD byte stores in both arms and the measured assembly rows."""
from . import common


def n(rng, v):
    return rng.choice([str(v), str(v), hex(v)])


def variants(rng):
    o = rng.choice([0, 4, 0x10, 7])
    same, middle, last = rng.choice([(1, 2, 3), (0, 5, 9), (0x20, 0x21, 0x22), (1, 1, 1)])
    base = rng.choice(["a0", "arg0", "p"])

    def store(off, val, b=None):
        return f"M2C_FIELD({b or base}, {rng.choice(['u8', 's8'])} *, {n(rng, off)}) = {n(rng, val)};"
    yes = [store(o, same), store(o + 2, same), store(o + 1, middle)]
    no = [store(o, rng.choice([same, middle])), store(o + 1, rng.choice([same, middle])), store(o + 2, rng.choice([same, middle, 4]))]
    after = store(o + 3, last)
    if rng.random() < .15:
        yes[1] = store(o + 2, same, "q")
    if rng.random() < .1:
        after = store(o + 3, last + 1)
    if rng.random() < .1:
        yes[0], yes[1] = yes[1], yes[0]
    if rng.random() < .1:
        no = no[:2]
    src = f"void f(u8 *a0, int c) {{\n    if (c != 0) {{\n        " + "\n        ".join(yes) + "\n    } else {\n        " + "\n        ".join(no) + "\n    }\n    " + after + "\n}\n"
    if rng.random() < .1:
        src = src.replace("    }\n    M2C", "    } /* x */\n    M2C", 1)
    header = rng.choice(["", "", "", f"#define {base} 3\n"])
    t_o = [o, o + 1, o + 2]
    if rng.random() < .1:
        t_o[1] += 1
    tgt = [f"addiu $v0, $zero, {n(rng, same)}", f"addiu $v1, $zero, {n(rng, middle)}", f"sb $v0, {n(rng, t_o[0])}($a0)",
           f"sb $v0, {n(rng, t_o[2])}($a0)", f"addiu $v0, $zero, {n(rng, last)}", "j .L1", f"sb $v1, {n(rng, t_o[1])}($a0)"]
    cand = [f"addiu $v0, $zero, {n(rng, same)}", f"sb $v0, {n(rng, o)}($a0)", f"sb $v0, {n(rng, o + 2)}($a0)",
            f"addiu $v0, $zero, {n(rng, middle)}", "j .L2", f"sb $v0, {n(rng, o + 1)}($a0)"]
    if rng.random() < .05:
        cand[0] = "addiu $v0, $zero, 010"
    rows = []
    for i in range(max(len(tgt), len(cand))):
        l = tgt[i] if i < len(tgt) else ""
        r = cand[i] if i < len(cand) else ""
        rows.append([i, rng.choice(["  ", ""]) + l.replace(", ", rng.choice([", ", ",  "])), r])
    if rng.random() < .1:
        rows = rows[:-1]
    if rng.random() < .1:
        src = common.c_text(rng, 4) + src
    return [src, rng.choice(["f"] * 9 + ["g"]), header, rows]


FUNCTIONS = {"measured_branch_byte_stores.variants": variants}
