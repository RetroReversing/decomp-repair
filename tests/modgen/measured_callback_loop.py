"""Generators for measured_callback_loop: target assembly with the receive loop, indexed `jalr` callback and prologue addresses, and the
m2c C it was measured against. `rewrite` takes a symbol resolver (a Python callable); WRAPPERS runs the real function with RESOLVE, and
rust/src/modules/measured_callback_loop.rs `stand_in` is its twin: `D_XXXXXXXX` -> that address, plus the table below."""
import re

SYMS = {"sTable": 0x80100000, "sOther": 0x80100100, "sRes": 0x80100200, "sAlt": 0x80100300}


def RESOLVE(symbol):
    m = re.fullmatch(r"D_([0-9A-Fa-f]{8})", symbol)
    if m:
        return int(m[1], 16)
    return SYMS.get(symbol)


def asm_lines(rng, p):
    L = []
    for reg, expr in p["addrs"]:
        L += [f"lui {reg}, %hi({expr})", f"addiu {reg}, {reg}, %lo({expr})"]
    L.append(rng.choice([f"move {p['arg']}, $a0", f"addu {p['arg']}, $a0, $zero", f"move {p['arg']}, $a0"] if rng.random() > .05 else ["move $s6, $a0"]))
    L += [f"addiu $a0, {p['arg']}, {p['off']}", f"{p['lab']}:", f"addiu $a1, $sp, {p['slot']}", f"jal {p['recv']}", "nop"] if False else \
         [f"addiu $a0, {p['arg']}, {p['off']}", f"{p['lab']}:", f"addiu $a1, $sp, {p['slot']}", f"jal {p['recv']}"]
    w = "$v0"
    L += [f"lhu {w}, {p['field']}({p['arg']})", f"lw $a0, {p['slot2']}($sp)", f"sll {w}, {w}, 2", f"addu {w}, {w}, {p['tabreg']}",
          f"lw {w}, {rng.choice(['0', '0x0', ''])}({w})", f"jalr {w}", "nop"]
    L += [f"lw $a0, {p['slot3']}($sp)"]
    if rng.random() < .3:
        L.append(f"sw $a0, 0x4({p['arg']})")
    L += ["jal getthing", f"sw {p['resreg']}, {p['sfield']}($a0)", f"j {p['lab']}", f"addiu $a0, {p['arg']}, {p['off2']}"]
    out = []
    for i, line in enumerate(L):
        out.append(f"/* {i * 4:X} {0x80001000 + i * 4:08X} {i:08X} */  {line}" + (rng.choice(["", "  # c", " /* x */"]) if rng.random() < .2 else ""))
    return "\n".join(out) + "\n"


def args(rng):
    name = rng.choice(["func_80001000", "f"])
    off = rng.choice(["0x20", "0x20", "0x30", "32"])
    slot = rng.choice(["0x10", "0x14"])
    field = rng.choice(["0x24", "0x28"])
    sfield = rng.choice(["0x8", "0xC"])
    p = dict(arg="$s0", off=off, off2=off if rng.random() > .05 else "0x40", lab=".L80001010", slot=slot, slot2=slot if rng.random() > .05 else "0x18", slot3=slot,
             recv=rng.choice(["recv", "osRecvMesg"]), field=field, tabreg="$s1", resreg="$s3", sfield=sfield)
    p["addrs"] = [("$s1", "sTable"), ("$s2", "sOther + 0x10"), ("$s3", "sRes + 0x20")]
    if rng.random() < .05:
        p["addrs"][2] = ("$s3", "sRes + 0x30")
    if rng.random() < .05:
        p["tabreg"] = "$s2"
    if rng.random() < .05:
        p["addrs"].append(("$s1", "sAlt"))
    if rng.random() < .03:
        p["addrs"].pop(1)
    asm = asm_lines(rng, p)
    if rng.random() < .03:
        asm = asm.replace("lhu", "lhx")
    typed = rng.random() < .3
    b = (lambda sym, o: f"((u8 *)&{sym} + {o})") if typed else (lambda sym, o: f"&{sym} + {o}")
    cur, task, tab, oth = "cursor", "task", "tab", "oth"
    ext = ["extern M2C_UNK sTable;", "extern M2C_UNK sOther;", "extern M2C_UNK sRes;"]
    if rng.random() < .05:
        ext.pop(rng.randrange(2))
    call = rng.choice([f"    *((M2C_FIELD(arg0, u16 *, {field}) * 4) + {tab})({task});", f"    (*(void (**)(void *))((u8 *){tab} + M2C_FIELD(arg0, u16 *, {field}) * 4))({task});",
                       f"    *((M2C_FIELD(arg0, u16 *, {field}) * 4) + {tab})({task});"])
    if rng.random() < .05:
        call = call.replace(tab, oth)
    store = rng.choice([f"    M2C_FIELD({task}, void **, {sfield}) = (void *) (&sRes + 0x20);", f"    M2C_FIELD({task}, void **, {sfield}) = (void *) (((u8 *)&sRes + 0x20));",
                        f"    M2C_FIELD({task}, void **, {sfield}) = (void *) (&sRes + 0x20);"])
    lines = ext + [f"void {name}(void *arg0) {{", f"    void *{cur};", f"    void *{tab};", f"    void *{oth};",
                   f"    {tab} = {b('sTable', '0x0')};", f"    {oth} = {b('sOther', '0x10')};",
                   f"    {cur} = arg0 + {off};", "Lbl:", f"    {p['recv']}({cur}, &{task}, 5);", call, store]
    if rng.random() < .08:
        lines.insert(-2, rng.choice(["    if (x) { return; }", "    continue;", "    foo();"]))
    lines += [f"    {cur} = arg0 + {off};", "    goto Lbl;", "}"]
    src = "\n".join(lines) + "\n"
    if rng.random() < .05:
        src = src.replace("void *tab;", "")
    if rng.random() < .04:
        src = src.replace("goto Lbl;", "goto Lbl;\n    goto Lbl;")
    header = rng.choice(["", "", "", "extern int sOther;\n", "#define K 1\n", "/* D_80100200 */"])
    if rng.random() < .04:
        header += PREFIX_TEXT
    return [src, name if rng.random() < .96 else "g", asm, header, 1 if rng.random() > .04 else 0]


PREFIX_TEXT = "int __m2c_callback_x;\n"


def applies_args(rng):
    a = args(rng)
    return [a[2]]


FUNCTIONS = {"measured_callback_loop.rewrite": args, "measured_callback_loop.applies": applies_args}


def _rewrite(source, name, asm, header, flag):
    from decomprepair import measured_callback_loop as m
    return m.rewrite(source, name, asm, header, resolve=RESOLVE if flag else None)


WRAPPERS = {"measured_callback_loop.rewrite": _rewrite}
