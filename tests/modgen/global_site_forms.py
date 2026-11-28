"""Generators for global_site_forms (tests/module_diff.py): float products and tests of byte globals plus spimdisasm-spelled loads."""
SYMS = ["D_80001000", "gSceneType", "sMode", "sFlag"]
OPS = ["lbu", "lb", "lhu", "lh", "lw"]


def use(rng, sym):
    r = rng.random()
    if r < .2:
        return f"x = ({sym} - 1) * {rng.choice(['2.0f', '3', '.5'])};"
    if r < .3:
        return f"x = ({sym}+{rng.randint(1, 9)})*2.0f;"
    if r < .5:
        return f"x = {sym} * {rng.choice(['1.5f', '2', '0.25'])};"
    if r < .65:
        return f"if ({sym} != 0) {{ y = 1; }}"
    if r < .7:
        return f"if ({sym} == 0) {{ y = 2; }}"
    if r < .85:
        return f"if ({sym} < {rng.choice(['23', '0x17', '5'])}) {{ y = 3; }}"
    if r < .93:
        return f"if ({sym} >= {rng.choice(['3', '0x20'])}) {{ y = 4; }}"
    return rng.choice([f"x = {sym};", f"x = {sym} * y;", f"z = foo({sym});", f"x = {sym} != 0x1;"])


def source(rng, syms):
    out = []
    for s in syms:
        out.append(f"extern {rng.choice(['u8', 's8', 's16', 'int'])} {s};" if rng.random() < .9 else f"{rng.choice(['u8', 'int'])} {s};")
    out.append("void f(void) {")
    for _ in range(rng.randint(1, 6)):
        out.append("    " + use(rng, rng.choice(syms)))
    out.append("}")
    return "\n".join(out)


def num(rng, v):
    return rng.choice([str(v), hex(v)]) if rng.random() < .97 else "0" + str(v) if v > 7 else "00"


def asm(rng, syms):
    out = ["glabel f", "/* 000000 00000000 */ nop"]
    ops = {s: rng.choice(OPS) for s in syms}
    for _ in range(rng.randint(1, 8)):
        s = rng.choice(syms)
        op = ops[s] if rng.random() < .85 else rng.choice(OPS)
        reg = rng.choice(["$v0", "$v1", "$t0"])
        out.append(rng.choice(["", "/* 10 */ "]) + f"{op} {reg}, %lo({s})($at)")
        r = rng.random()
        if r < .3:
            out.append(f"addiu {reg}, {reg}, {rng.choice(['', '-'])}{num(rng, rng.randint(1, 9))}")
        elif r < .5:
            d = rng.choice(["$v0", "$at", "$t1"])
            out.append(f"slti{rng.choice(['', 'u'])} {d}, {reg}, {num(rng, rng.randint(1, 30))}")
            if rng.random() < .85:
                out.append(f"{rng.choice(['beqz', 'bnez', 'beqzl'])} {d if rng.random() < .85 else reg}, .L80001234")
        elif r < .65:
            out.append(f"{rng.choice(['beqz', 'bnez', 'bnezl'])} {reg if rng.random() < .85 else '$a0'}, .L80002000")
        elif r < .8:
            out.append(f"mtc1 {reg}, $f4")
        elif r < .9:
            out.append(rng.choice(["nop", "jr $ra", ".L80001234:", "addu $v0, $v0, $v1"]))
    if rng.random() < .05:
        out.append(f"addiu $v0, $v0, 1 /* c */")
    return rng.choice(["\n", "\r\n", "\n\n"]).join(out)


def variants(rng):
    syms = rng.sample(SYMS, rng.randint(1, 3))
    a = asm(rng, syms) if rng.random() < .97 else rng.choice(["", None])
    return [source(rng, syms), rng.choice(["f"] * 19 + ["g"]), a]


FUNCTIONS = {"global_site_forms.variants": variants}
