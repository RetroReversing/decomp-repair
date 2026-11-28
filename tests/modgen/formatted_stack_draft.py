"""Generators for formatted_stack_draft (tests/module_diff.py): MIPS text of `getter(); clamp; writer(&sp, &fmt, v)` and the C that reads it."""
from decomprepair import formatted_stack_draft as fsd


def _lines(rng, slot):
    sra = rng.choice(["31", "31", "0x1f", "0x1F", "30"])
    mask = rng.choice(["65535", "0xFFFF", "0xffff", "255"])
    body = [f"jal {rng.choice(['getVal', 'func_80001000'])}", "nop", "nor $v1, $zero, $v0", f"sra $v1, $v1, {sra}", "and $v0, $v0, $v1",
            f"addiu $a0, $sp, {slot}", "lui $a1, %hi(D_FMT)", rng.choice(["addiu $a1, $a1, %lo(D_FMT)"] * 5 + ["addiu $a1, $a1, %lo(D_OTHER)"]),
            "jal sprintf", f"andi $a2, $v0, {mask}"]
    pre = [rng.choice(["addiu $sp, $sp, -0x40", "sw $ra, 0x1c($sp)"])]
    post = []
    for off in range(slot, slot + 3):
        if rng.random() < .93:
            post.append(f"lbu $t{rng.randint(0, 3)}, {off}($sp)")
    if rng.random() < .15:
        post.append(rng.choice(["lw $t0, 0x20($sp)", "sb $zero, %d($sp)" % (slot + 3), "lb $t1, %d($sp)" % (slot + 1), "lbu $t1, %d($sp)" % (slot + 3)]))
    if rng.random() < .1:
        pre.append(f"lbu $t9, {slot}($sp)")
    lines = pre + body + post + ["jr $ra", "nop"]
    if rng.random() < .3:
        lines = [("  " + l if rng.random() < .5 else l.replace(" ", "   ")) for l in lines]
    return lines


def target(rng):
    slot = rng.choice([16, 20, 0x18, 0x1c, 60, 64, 22, 12, 24, 0x28])
    return [_lines(rng, rng.choice([str(slot), hex(slot)]) if False else slot)]


def _call(match):
    return None if match is None else (match["getter"], match["slot"], match["format"], match["writer"], match.start(), match.end())


def python_target(lines):
    return _call(fsd.target(lines))


python_target.__name__ = "target"


def rewrite(rng):
    slot = rng.choice([16, 20, 24, 0x1c, 32])
    h = lambda o: f"sp{o:X}"
    first, mid, last = h(slot), h(slot + 1), h(slot + 2)
    pad = rng.choice(["    ", "\t", "  "])
    mask = rng.choice(["0xFFFF", "65535", "0xffff"])
    sh = rng.choice(["31", "0x1F", "0x1f"])
    use = lambda n: rng.choice([f"{n} - 48", f"{n} != 0", f"{n} - 0x30"] * 6 + [f"{n} == 1", f"{n}"])
    uses = [f"    x = {use(n)};" for n in (first, mid, last)]
    if rng.random() < .04:
        uses.pop(rng.randrange(3))
    if rng.random() < .04:
        uses.append(f"    y = {mid};")
    decls = "\n".join(f"{pad}u8 {n};" for n in ((first, mid, last) if rng.random() < .05 else (first,)))
    if rng.random() < .04:
        decls = decls.replace(f"u8 {first};", f"s8 {first};")
    call = f"{pad}v = getVal(a);\n{pad}sprintf(&{first}, &D_FMT, v & ((s32) ~v >> {sh}) & {mask});\n"
    if rng.random() < .04:
        call = call.replace("v & ((s32)", "w & ((s32)")
    local = "__repair_format_bytes" if rng.random() < .05 else ""
    src = f"void f(s32 a)\n{{\n{pad}s32 v;\n{decls}\n{call}" + "\n".join(uses) + f"\n{local}\n}}\n"
    header = "" if rng.random() < .97 else "extern int __repair_format_bytes;"
    getter = "getVal" if rng.random() < .95 else "other"
    return [src, "f" if rng.random() < .95 else "g", header, getter, rng.choice([str(slot)] * 5 + [hex(slot)]), "D_FMT", "sprintf"]


class _Call(dict):
    pass


def python_rewrite(source, name, header, getter, slot, fmt, writer):
    return fsd.rewrite(source, name, header, {"getter": getter, "slot": slot, "format": fmt, "writer": writer})


FUNCTIONS = {"formatted_stack_draft.target": target, "formatted_stack_draft.rewrite": rewrite}
WRAPPERS = {"formatted_stack_draft.target": python_target, "formatted_stack_draft.rewrite": python_rewrite}
