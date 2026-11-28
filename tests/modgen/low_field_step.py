"""Generators for low_field_step: `t = *p; *p = (t & 0xF8) | ((t & 7) - 1);` and the inline read form, with spoilers."""

PTRS = ["*p", "*(u8 *)p", "s->flags", "*(u8*)&D_80001000", "(*p)", "*q"]


def load_form(rng, ind):
    t = rng.choice(["t", "n", "tmp"])
    lhs = rng.choice(PTRS)
    value = lhs if rng.random() < .85 else rng.choice(PTRS)
    if rng.random() < .3:
        value = f"(u8) {value}"
    keep = rng.choice(["0xF8", "0xf8", "248", "7"])
    low = rng.choice(["7", "0x7", "3"])
    op = rng.choice("-+-")
    by = rng.choice(["1", "2", "0x1"])
    k = f"({t} & {keep})"
    st = f"(({t} {rng.choice(['&', '&', '|'])} {low}) {op} {by})" if rng.random() < .95 else f"({t} & {low}) {op} {by}"
    rhs = f"{k} | {st}" if rng.random() < .6 else f"{st} | {k}"
    if rng.random() < .1:
        rhs += f" | {t}"
    extra = rng.choice(["", "", f"{ind}use({t});\n", f"{ind}{t} = 3;\n"])
    return f"{ind}{t} = {value};\n{ind}{lhs} = {rhs};\n{extra}"


def inline_form(rng, ind):
    lhs = rng.choice(["*(u8 *)(p + 4)", "*(u16 *) q", "*(s32 *)(a)", "*p", "(*(u8 *)p)++"])
    cast = rng.choice(["", "", "(u8) ", "(u16)"])
    base = lhs
    keep = f"({base} & {rng.choice(['0xF8', '7'])})"
    step = f"((({base}) & {rng.choice(['7', '0x7'])}) {rng.choice('-+')} 1)"
    if rng.random() < .8:
        step = f"(({base} & 7) - 1)"
    body = rng.choice([f"{keep} | {step}", f"{step} | {keep}", f"({keep} | {step})", f"{keep} | {step} | 1"])
    if rng.random() < .1:
        base2 = "*(u8 *)r"
        body = body.replace(base, base2, 1)
    return f"{ind}{lhs} = {cast}{body};\n"


def args(rng):
    name = rng.choice(["f"] * 9 + ["Foo::bar"])
    ind = rng.choice(["    ", "\t", ""])
    body = "".join(rng.choice([load_form, inline_form])(rng, ind) for _ in range(rng.randint(1, 3)))
    decl = rng.choice(["", "    u8 t;\n", f"    int {rng.choice(['__repair_low', 'z'])};\n"])
    src = f"void {name}(u8 *p) {{\n{decl}{body}}}\n"
    return [src, name if rng.random() < .95 else "g"]


FUNCTIONS = {"low_field_step.variants": args}
