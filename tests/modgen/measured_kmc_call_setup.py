"""Generators for measured_kmc_call_setup: (source, name, header, rows) for the five KMC call-setup repairs, with perturbations."""
NAME = "f"

MASK_ASM = """move $a0, $s2
jal {call}
move $a1, $zero
andi $v0, $s1, {mask}
beqz $v0, 36
move $a0, $s2
j {nm}+40
addiu $a1, $zero, 1
move $a1, $zero
jal {call}
nop"""
MASK_SRC = """
void {nm}(s32 ctx, s32 value) {{
    s32 state;
    s32 flag;
    flag = value & {smask};
    if (value & 8) {{
        refresh(ctx);
        {call}(ctx, 0);
        flag = value & {smask};
    }}
    if (flag != 0) {{
        state = 1;
        {call}(ctx, state);
    }} else {{
        state = 0;
        {call}(ctx, state);
    }}
}}
"""
KEEP_ASM = """addiu $sp, $sp, -24
sw $ra, 16($sp)
lw $v0, {rec}($a0)
lw $v1, {first}($v0)
lw $a3, {second}($v0)
subu $v1, $v1, $a3
mult $a1, $v1
mflo $v1
lui $v0, 20971
ori $v0, $v0, 34079
{mid}lw $v0, {rec}($a0)
jal {call}
lw $a1, {field}($v0)
lw $ra, 16($sp)
jr $ra
addiu $sp, $sp, 24"""
KEEP_SRC = """
void {call}(s32, void *, s32);
void {nm}(void *ctx, s32 amount) {{
    s32 value;
    void *base;
    void *obj;
    base = M2C_FIELD(ctx, void **, {rec});
    value = M2C_FIELD(base, s32 *, {second});
    obj = M2C_FIELD(ctx, void **, 36);
    M2C_FIELD(obj, s32 *, 4) = (s32) (((amount * (M2C_FIELD(base, s32 *, {first}) - value)) / 100) + value);
    {call}(M2C_FIELD(M2C_FIELD(ctx, void **, {rec}), s32 *, {field}), obj, value);
}}
"""
GLOBAL_ASM = """lw $v1, ($s1)
lhu $v0, {hw}($v1)
lui $a0, %hi({gl})
lw $a0, %lo({gl})($a0)
move $s0, $zero
addiu $v0, $v0, -{delta}
sh $v0, {hw}($v1)
lw $a2, {field}($a0)
addiu $a1, $zero, {second}
jal {call}
addiu $a0, $zero, {first}"""
GLOBAL_SRC = """
extern void *{gl};
void {nm}(void *item) {{
    void *base;
    s32 result;
    base = M2C_FIELD(item, void **, 0);
    result = 0;
    M2C_FIELD(base, u16 *, {hw}) = (u16) (M2C_FIELD(base, u16 *, {hw}) - {sdelta});
    {call}({first}, {second}, M2C_FIELD({gl}, s32 *, {field}));
}}
"""
EVENT_ASM = """addiu $sp, $sp, -56
addiu $a0, $s4, {queue}
addiu $a1, $sp, {record}
move $a2, $s5
addiu $v0, $zero, {tag}
sh $v0, {record}($sp)
jal {call}
sw $s3, {payload}($sp)"""
EVENT_SRC = """
void {nm}(void *queue, void *input, s32 delay) {{
    s16 sp{rh};
    void *sp{ph};
    prepare(input, delay);
    sp{rh} = {tag};
    sp{ph} = input;
    {call}(queue + {squeue}, &sp{rh}, delay);
}}
"""
LOOP_ASM = """jal {prep}
move $a0, $zero
andi $a2, $s0, 255
move $a0, $a2
move $a1, $a2
jal {call}
addiu $a3, $zero, 1
addiu $s0, $s0, 1
andi $v0, $s0, 65535
beqz $v0, 36
andi $a2, $s0, 255"""
LOOP_SRC = """
void {nm}(void) {{
    s32 index;
    s32 byte;
    index = 0;
    {prep}(0);
    byte = 0 & {smask};
    do {{
        {call}(byte, byte, byte, 1);
        index += 1;
        byte = index & {smask};
    }} while (!(index & {sstop}));
}}
"""


def rows_of(lines, repl, extra=(), length=34):
    rows = [("r" if line in repl else " ", line, repl.get(line, line)) for line in lines]
    rows += [(">", "", line) for line in extra]
    return rows + [(" ", "", "")] * max(length - len(rows), 0)


def num(rng, spoil=.1):
    n = rng.choice([4, 6, 8, 12, 16, 20, 32, 36])
    return n + 1 if rng.random() < spoil else n


def num_text(rng, v):
    return rng.choice([str(v), hex(v), str(v) + "U"]) if rng.random() < .2 else str(v)


def case(rng):
    nm = NAME
    kind = rng.choice(["mask", "keep", "global", "event", "loop"])
    call = rng.choice(["pause", "send", "visit"])
    if kind == "mask":
        mask = rng.choice([16, 32, 64])
        sm = mask if rng.random() > .1 else mask * 2
        asm = MASK_ASM.format(call=call, mask=mask, nm=nm if rng.random() > .1 else "g")
        src = MASK_SRC.format(nm=nm, call=call, smask=num_text(rng, sm))
        rows = rows_of(asm.splitlines(), {f"andi $v0, $s1, {mask}": ""} if rng.random() > .08 else {})
        if rng.random() < .1:
            src = src.replace("refresh(ctx)", "refresh(flag)")
    elif kind == "keep":
        rec, first, second, field = 20, 4, 8, 32
        asm = KEEP_ASM.format(call=call, rec=rec, first=first, second=second, field=field,
                              mid="addiu $v1, $v1, 1\n" if rng.random() < .3 else "")
        s_rec = rec if rng.random() > .08 else 24
        src = KEEP_SRC.format(nm=nm, call=call, rec=s_rec, first=first, second=second if rng.random() > .08 else 9, field=field)
        repl = {f"lw $a1, {field}($v0)": f"lw $a0, {field}($v0)"} if rng.random() > .08 else {}
        rows = rows_of(asm.splitlines(), repl, ("move $a3, $a1",) if rng.random() > .08 else ())
        hdr = rng.choice(["", "", "", f"void {call}(s32, void *, s32);", f"int __repair_first_value;"])
        return [src, nm, hdr, rows]
    elif kind == "global":
        hw, delta, field, second, first = 6, 12, 8, 1, 3
        asm = GLOBAL_ASM.format(gl="global", hw=hw, delta=delta, field=field, second=second, first=first, call=call)
        src = GLOBAL_SRC.format(nm=nm, gl="global", hw=hw, sdelta=delta if rng.random() > .1 else 13, first=first, second=second, field=field, call=call)
        sh = f"sh $v0, {hw}($v1)"
        rows = rows_of(asm.splitlines(), {sh: ""} if rng.random() > .08 else {}, (sh,) if rng.random() > .08 else ())
        if rng.random() < .1:
            src = src.replace("extern void *global;", "")
    elif kind == "event":
        rec = 16
        payload = rec + 4 if rng.random() > .08 else rec + 8
        asm = EVENT_ASM.format(queue=32, record=rec, tag=4, call=call, payload=payload)
        src = EVENT_SRC.format(nm=nm, rh=f"{rec:X}" if rng.random() > .08 else "18", ph=f"{rec + 4:X}", tag=4, squeue=32, call=call)
        repl = {"addiu $sp, $sp, -56": rng.choice(["addiu $sp, $sp, -48", "addiu $sp, $sp, -48", "addiu $sp, $sp, -52"])}
        if rng.random() > .08:
            repl[f"sw $s3, {payload}($sp)"] = ""
        rows = rows_of(asm.splitlines(), repl)
        hdr = rng.choice(["", "", "", "#define event_tag something"])
        return [src, nm, hdr, rows]
    else:
        asm = LOOP_ASM.format(prep="prepare", call="visit")
        src = LOOP_SRC.format(nm=nm, prep="prepare", call="visit", smask=255 if rng.random() > .08 else 127, sstop=65535)
        rows = rows_of(asm.splitlines(), {})
        if rng.random() > .08:
            rows[2] = ("|", "andi $a2, $s0, 255", "move $a2, $zero")
        if rng.random() < .1:
            src = src.replace("index += 1;", "index += 2;")
        elif rng.random() < .1:
            src = src.replace("prepare(0);", "prepare(0); mutate(&index);")
    return [src, nm, "", rows]


def args(rng):
    a = case(rng)
    if rng.random() < .03:
        a[3] = a[3][:rng.choice([5, 20, 30])]  # too few rows
    if rng.random() < .04:
        a[1] = "zz"
    return a


FUNCTIONS = {"measured_kmc_call_setup.variants": args}
