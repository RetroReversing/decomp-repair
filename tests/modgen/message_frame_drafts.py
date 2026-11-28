"""Generators for message_frame_drafts: osCreateMesgQueue / osSendMesg / osRecvMesg frames (target assembly and m2c source)."""

def num(rng, v):
    return rng.choice([str(v), str(v), hex(v)]) + rng.choice(["", "", "", "U"] if False else [""])


def build(rng):
    extended = rng.random() < .45
    if extended:
        request, q, b = 16, 40, 64
    else:
        q = rng.choice([16, 16, 24, 32])
        request, b = q + 24, q + 40
    ret = request + 12
    kind = rng.choice([5, 9, 0x10, 300, 40000])
    reg = rng.choice(["$s0", "$s1", "$s7"])
    ready, mailbox = rng.choice(["gReady", "ready_flag"]), rng.choice(["gMailbox", "mbox"])
    branch = "bnez" if extended else "beqz"
    lines = [f"lui $v0, %hi({ready})", f"lw $v0, %lo({ready})($v0)", f"{branch} $v0, .L1", "nop"]
    lines += [f"addiu $a0, $sp, {num(rng, q)}", f"addiu $a1, $sp, {num(rng, b)}", "jal osCreateMesgQueue", "addiu $a2, $zero, 1"]
    lines += [f"addiu {reg}, $sp, {num(rng, q)}", f"addiu $v0, $zero, {num(rng, kind)}", f"sh $v0, {num(rng, request)}($sp)", f"sw $a3, {request + 8}($sp)"]
    if extended:
        lines += [f"sb $a1, {request + 16}($sp)", f"sh $a2, {request + 18}($sp)"]
    lines += [f"lui $a0, %hi({mailbox})", f"addiu $a0, $a0, %lo({mailbox})", f"addiu $a1, $sp, {num(rng, request)}", "addiu $a2, $zero, 1", rng.choice(["nop", "move $a3, $zero"])]
    lines += ["jal osSendMesg", f"sw {reg}, {request + 4}($sp)", f"move $a0, {reg}", "move $a1, $zero", "jal osRecvMesg", "addiu $a2, $zero, 1", f"lw $v0, {ret}($sp)", "jr $ra", "nop"]
    if rng.random() < .3:
        lines.insert(rng.randint(0, len(lines)), rng.choice(["glabel func_80001000", ".L1:", "endlabel func_80001000", "  nop  "]))
    # mutations
    r = rng.random()
    if r < .25:
        i = rng.randrange(len(lines))
        m = rng.choice(["drop", "dup", "swap", "tweak"])
        if m == "drop":
            del lines[i]
        elif m == "dup":
            lines.insert(i, lines[i])
        elif m == "swap" and len(lines) > 1:
            j = rng.randrange(len(lines))
            lines[i], lines[j] = lines[j], lines[i]
        else:
            lines[i] = lines[i].replace("$sp", "$fp", 1) if rng.random() < .5 else lines[i].replace("1", "2", 1)
    # source
    rq, rb, rc, rbk, rd, rr, rf, rx = (f"sp{o:X}" for o in (q, b, request, request + 4, request + 8, request + 12, request + 16, request + 18))
    name = "func_80001234"
    if extended:
        void = rng.random() < .25
        params = "void" if void else "s8 a, s32 b, s16 c"
        vals = {rd: "0" if void else "b", rf: "0" if void else "a", rx: "0" if void else "c"}
        decls = f"s16 {rc}; M2C_UNK *{rbk}; s32 {rd}; s8 {rf}; s16 {rx}; M2C_UNK {rq}; M2C_UNK {rb}; "
        pre = f"if ({ready} == 0) {{ return -1; }} "
        post = ""
    else:
        params = "s32 a"
        vals = {rd: "a"}
        decls = f"M2C_UNK {rq}; s16 {rc}; M2C_UNK *{rbk}; s32 {rd}; M2C_UNK {rb}; "
        pre = f"if ({ready} != 0) {{ "
        post = " } return 0;"
    writes = [(rc, str(kind) if rng.random() < .95 else "7")] + list(vals.items())
    if rng.random() < .1:
        writes[-1] = (writes[-1][0], "99")
    if rng.random() < .1:
        writes.append((rd, "1"))
    rng.shuffle(writes)
    fields = " ".join(f"{k} = {v};" for k, v in writes) + " "
    body = f"{decls}{pre}osCreateMesgQueue(&{rq}, &{rb}, 1); {fields}{rbk} = &{rq}; osSendMesg(&{mailbox}, &{rc}, 1); osRecvMesg(&{rq}, 0, 1); return {rr};{post}"
    if rng.random() < .05:
        body = body.replace("osSendMesg", "osSendX")
    sep = rng.choice([" ", "\n    "])
    body = body.replace("; ", ";" + sep)
    src = f"s32 {name}({params}) {{\n    {body}\n}}\n"
    if rng.random() < .1:
        src = "#define X 1\n" + src
    return src, name, lines


def rewrite_args(rng):
    src, name, lines = build(rng)
    ctx = "" if rng.random() < .97 else "__repair_message_x"
    return [src, name if rng.random() < .97 else "other", ctx, lines]


def evidence_args(rng):
    return [build(rng)[2]]


FUNCTIONS = {"message_frame_drafts.rewrite": rewrite_args, "message_frame_drafts.evidence": evidence_args}
