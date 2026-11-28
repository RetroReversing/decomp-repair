"""Generators for measured_record_ramp: the generated ramp body with renamed locals and offsets, with and without its assembly evidence."""
from . import common

NAMES = ["slot", "displacement", "step", "counter", "scaled", "count", "level", "table", "owner", "write_item", "rows"]
POOL = ["a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k", "m", "n", "p", "write_item", "q_x"]
HEX = lambda v: hex(v)


def source(rng, offs, ident):
    n = dict(zip(["masked", "offset", "step", "counter", "value", "count", "level", "table", "obj", "callee", "label"], ident))
    t, c, s_, e, a = offs
    return f'''void {rng.choice(["update", "update", "other"])}(void *{n["obj"]}) {{
    s32 {n["masked"]};
    s32 {n["offset"]};
    s32 {n["step"]};
    s32 {n["counter"]};
    s32 {n["value"]};
    u16 {n["count"]};
    short {n["level"]};
    void *{n["table"]};
    {n["table"]} = M2C_FIELD({n["obj"]}, void **, {t});
    {n["count"]} = M2C_FIELD({n["obj"]}, u16 *, {c});
    {n["level"]} = M2C_FIELD({n["table"]}, u8 *, {s_});
    {n["step"]} = (s32) (M2C_FIELD({n["table"]}, u8 *, {e}) - {n["level"]}) / (s32) ({n["count"]} - 1);
    {n["counter"]} = 0;
    if ({n["count"]} != 0) {{
        {n["value"]} = {n["level"]} * 5;
        {n["label"]}: {{
            {n["masked"]} = {n["counter"]} & 0xFFFF;
            {n["offset"]} = {n["masked"]} * 0xC;
            {n["callee"]}({n["obj"]}, {n["masked"]}, (s16) {n["level"]}, M2C_FIELD(M2C_FIELD({n["obj"]}, void **, {t}), s32 *, {a}) + {n["offset"]} + 6);
            {n["counter"]} += 1;
            M2C_FIELD(({n["offset"]} + M2C_FIELD(M2C_FIELD({n["obj"]}, void **, {t}), s32 *, {a})), s16 *, 4) = (s16) ({n["value"]} * 2);
            {n["value"]} += {n["step"]} * 5;
            {n["level"]} += {n["step"]};
        }}
        if ((u32) ({n["counter"]} & 0xFFFF) < (u16) M2C_FIELD({n["obj"]}, u16 *, {c})) goto {n["label"]};
    }}
}}'''


def generate(rng):
    ident = rng.sample(POOL, 11) if rng.random() < .93 else [rng.choice(POOL) for _ in range(11)]
    ident[9] = rng.choice(["write_item", ident[9]])
    nums = [0x78, 0x88, 0x14, 0x17, 0x1C]
    offs = [HEX(v) if rng.random() < .9 else str(v) for v in nums]
    if rng.random() < .04:
        offs[rng.randrange(5)] = "012"
    src = source(rng, offs, ident)
    # evidence: derived from the offsets when the generator wants it to fit
    o = [int(x, 0) if not x.startswith("0") or x.startswith("0x") else 0 for x in offs]
    ops = ["lw", "lhu", "lbu", "lbu", "lw"]
    asm = ["sll $s0, $a1, 1", "addu $s0, $s0, $a1", "sll $s0, $s0, 2", "div $zero, $v1, $v0", "mflo $s5", f"jal {ident[9]}"]
    for op, v in zip(ops, o):
        asm.append(f"{op} $a0, {rng.choice([hex(v), str(v)])}($s2)")
    asm.sort(key=lambda x: 0)
    if rng.random() < .9:
        asm = ["sll $s0, $a1, 1", "addu $s0, $s0, $a1", "sll $s0, $s0, 2"] + [x for x in asm if x[:3] not in ("sll", "add")]
    if rng.random() < .08:
        asm.remove(rng.choice(asm))
    if rng.random() < .05:
        asm.append(common.c_text(rng, 3))
    rows = [[rng.choice(["r", " ", "<"]), x if rng.random() < .95 else "  " + x.replace(" ", "   "), ""] for x in asm]
    if rng.random() < .05:
        rows.append(["r", "", ""])
    if rng.random() < .1:
        src = src.replace("goto", "observe(); goto", 1) if rng.random() < .5 else src.replace("s32 ", "volatile s32 ", 1) if rng.random() < .5 else src.replace("{\n", "{ /* c */\n", 1)
    header = rng.choice(["", "", "", f"#define {ident[rng.randrange(10)]} x", "int __repair_start;"])
    return [src, rng.choice(["update"] * 9 + ["other"]), header, rows]


FUNCTIONS = {"measured_record_ramp.variants": generate}
