"""Generators for measured_word_byte_packing (tests/module_diff.py): four byte stores of a word argument, the asm rows and the draft."""
import random


def variants(rng):
    offs = [rng.choice(["", "0", "1", "2", "3"]) for _ in range(4)]
    if rng.random() < .85:
        offs = ["1", "0", "2", "3"] if rng.random() < .5 else offs
    left = ["srl $v0, $a0, 8", f"sb $v0, {offs[0]}($a1)", "srl $v0, $a0, 16", f"sb $a0, {offs[1]}($a1)",
            "srl $a0, $a0, 24", f"sb $v0, {offs[2]}($a1)", "jr $ra", f"sb $a0, {offs[3]}($a1)"]
    if rng.random() < .1:
        left[rng.randrange(8)] = rng.choice(["nop", "srl $v0, $a0, 9"])
    rows = [[" ", l, l] for l in left]
    if rng.random() < .8:
        rows.append(["r", "", "nop"])
    dn = [o or "0" for o in offs]
    ob = [o if rng.random() < .8 else str(rng.choice([0, 1, 2, 3])) for o in dn]
    if rng.random() < .1:
        ob = [{"0": "0x0", "1": "1u"}.get(o, o) for o in ob]
    v, d = rng.choice([("value", "dst"), ("arg0", "arg1"), ("x", "x")])
    body = (f"    M2C_FIELD({d}, s8 *, {ob[0]}) = (s8) ({v} >> 8);\n    M2C_FIELD({d}, u8 *, {ob[1]}) = {v};\n"
            f"    M2C_FIELD({d}, s8 *, {ob[2]}) = (s8) ({v} >> 0x10);\n    M2C_FIELD({d}, s8 *, {ob[3]}) = (s8) ({v} >> 0x18);\n")
    ty = rng.choice(["u8"] * 9 + ["u32"])
    sig = f"void fn({ty} {v}, void *{d})"
    pre = rng.choice([""] * 6 + ["void fn(u8 a, void *b);\n", "#define dst 1\n", "int fn2;\n"])
    hdr = rng.choice([""] * 6 + ["void fn(u8 a, void *b);", "#define value 3"])
    src = f"{pre}{sig}\n{{\n{body}}}" + rng.choice([""] * 6 + ["\n"])
    return [src, "fn" if rng.random() < .97 else "nope", hdr, [tuple(r) for r in rows]]


FUNCTIONS = {"measured_word_byte_packing.variants": variants}
