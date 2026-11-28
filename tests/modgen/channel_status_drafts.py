"""Generators for channel_status_drafts (tests/module_diff.py): the PFS channel status draft and its assembly evidence."""
from . import common

REQUEST = "__osPfsRequestOneChannel"
RESULT = "__osPfsGetOneChannelData"


def num(rng, v):
    return rng.choice([str(v), hex(v), hex(v)]) if v < 10 or rng.random() < .5 else rng.choice([str(v), hex(v)])


def asm(rng, slot, reg, base=None, offset=0, timeout=None, dma="__osPfsRWInode"):
    flags = slot + 2
    buffer = slot + 8
    one = lambda v: rng.choice([str(v), hex(v)])
    fs = one(flags)
    lines = []
    if rng.random() < .5:
        lines.append("glabel func_80001234")
    lines.append(f"addiu {reg}, $sp, {one(buffer) if rng.random() < .93 else one(buffer + 4)}")
    if timeout:
        sym, val = timeout
        lines.append(f"addiu $v0, $zero, {val if rng.random() < .85 else val + 1}")
        for _ in range(rng.randint(0, 3)):
            lines.append("nop")
        lines += [f"lui $at, %hi({sym})", f"sb $v0, %lo({sym})($at)"]
    if base:
        lines += [f"lui {reg}, %hi({base} + {offset if rng.random() < .85 else offset + 4})", f"addiu {reg}, {reg}, %lo({base} + {offset})"]
    lines += [f"jal {REQUEST}", "nop"]
    for k in range(2):
        lines.append(f"jal {dma}" if rng.random() < .96 else "jal other")
        lines.append("nop")
        if rng.random() < .3:
            lines.append(f".L{k}:")
        lines.append(rng.choice([f"move $a1, {reg}", f"addu $a1, {reg}, $zero", f"move $a1, {reg}"]))
        if rng.random() < .5:
            lines.append("addiu $a2, $zero, " + rng.choice(["1", "0x1"]))
        lines += ["jal osRecvMesg", "nop"]
    lines.append(f"jal {RESULT}")
    st = [f"addiu $a1, $sp, {one(slot)}", f"lbu $v1, {fs if rng.random() < .96 else one(flags + 1)}($sp)", f"andi $v0, $v1, {rng.choice(['1', '0x1'])}",
          "beqz $v0, .L5", f"andi $v0, $v1, {rng.choice(['2', '0x2'])}", "bnez $v0, .L6", f"addiu $v0, $zero, {rng.choice(['2', '0x2'])}",
          f"lhu $v0, {fs if rng.random() < .97 else one(flags)}($sp)", f"addiu $v1, $zero, {rng.choice(['256', '0x100'])}", f"andi $v0, $v0, {rng.choice(['511', '0x1ff', '0x1FF'])}",
          "beq $v0, $v1, .L7", "nop", "j .L8", f"addiu $v0, $zero, {rng.choice(['1', '0x1'])}", f"lbu $v1, {fs if rng.random() < .97 else one(flags)}($sp)",
          f"andi $v1, $v1, {rng.choice(['4', '0x4'])}", "bnez $v1, .L9", f"addiu $v0, $zero, {rng.choice(['4', '0x4'])}"]
    if rng.random() < .1:
        st.pop(rng.randrange(len(st)))
    for line in st:
        lines.append(line)
        if rng.random() < .05:
            lines.append(".L0:")
    lines.append("jr $ra")
    lines = [("  " + l.replace(" ", "\t", 1) + " ") if rng.random() < .2 else l for l in lines]
    if rng.random() < .05:
        lines.insert(rng.randrange(len(lines)), f"jal {rng.choice(['osRecvMesg', REQUEST])}")
    return lines


def case(rng):
    slot = rng.choice([16, 20, 24, 32, 40, 48, 60, 64, 68, 18, 12])
    reg = rng.choice(["$s0", "$s3", "$s7", "$s1"])
    base = rng.choice([None, None, "gBuf"])
    offset = rng.choice([0, 8, 0x10])
    timeout = rng.choice([None, None, ("gTimeout", rng.choice([3, 5, 10]))])
    dma = "__osPfsRWInode"
    lines = asm(rng, slot, reg, base, offset, timeout, dma)
    data, queue, flags = f"sp{slot:X}", f"sp{slot + 8:X}", f"sp{slot + 2:X}"
    mail, channel = rng.choice([("arg0", "arg1"), ("mq", "ch")])
    result, scratch = rng.choice([("var_a", "var_b"), ("temp_v0", "temp_v1")])
    if rng.random() < .1:
        slot_src = slot + 4
        data, queue, flags = f"sp{slot_src:X}", f"sp{slot_src + 8:X}", f"sp{slot_src + 2:X}"
    addr = "&" + base if base else rng.choice(["D_80001000", "&D_80001000"])
    if base and rng.random() < .85:
        pointer = "p"
        addr = pointer
    pre = ""
    if rng.random() < .3:
        pre += "void *tmp;\n    "
    if timeout:
        pre += f"{timeout[0]} = {timeout[1] if rng.random() < .9 else timeout[1] + 1};\n    "
    body = pre + f"{REQUEST}({channel});\n    "
    if base:
        body += f"p = {rng.choice(['(char *)', ''])}&{base} + {offset};\n    "
    body += (f"{dma}(1, {addr});\n    osRecvMesg({mail}, &{queue}, 1);\n    {result} = {dma}(0, {addr});\n    osRecvMesg({mail}, &{queue}, 1);\n"
             f"    {RESULT}({channel}, &{data});")
    tests = (f"\n    if (!({flags} & 1) || ({scratch} = 2, (({flags} & 2) == 0))) {{\n        if (((u16) {flags} & {rng.choice(['0x1FF', '511'])}) != {rng.choice(['0x100', '256'])}) {{\n"
             f"            return 1;\n        }}\n        {scratch} = 4;\n        if (!({flags} & 4)) {{\n            {scratch} = {result};\n        }}\n        return {scratch};\n    }}\n    return {scratch};\n")
    if rng.random() < .06:
        tests = tests.replace("return 1;", "return 0;")
    decls = f"    M2C_UNK {data};\n    M2C_UNK {queue};\n    s32 {result};\n    s32 {scratch};\n"
    if rng.random() < .05:
        decls = decls.replace("M2C_UNK", "s32", 1)
    sig_t = rng.choice(["M2C_UNK", "s32"])
    src = f"s32 func_80001234(s32 {mail}, {sig_t} {channel}) {{\n{decls}    {body}{tests}}}\n"
    if rng.random() < .04:
        src = src.replace("s32 func_80001234(s32", "void func_80001234(s32")
    context = rng.choice(["", "", "extern int x;", "int __repair_channel_timeout;" if rng.random() < .1 else ""])
    return src, "func_80001234" if rng.random() < .96 else "missing", context, lines


def rewrite(rng):
    src, name, context, lines = case(rng)
    return [src, name, context, lines]


def evidence(rng):
    return [case(rng)[3]]


def evidence_python(lines):
    from decomprepair import channel_status_drafts as m
    r = m.evidence(lines)
    if r is None:
        return None
    status, dma, text = r
    return (status["slot"], status["flags"], status.start(), dma, text)


FUNCTIONS = {"channel_status_drafts.evidence": evidence, "channel_status_drafts.rewrite": rewrite}
WRAPPERS = {"channel_status_drafts.evidence": evidence_python}
