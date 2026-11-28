"""Generators for wide_pair_value (tests/module_diff.py): `f(0, 0)` calls of 64-bit callees and returned pairs stored one word each."""

WIDE = ["u64 a", "unsigned long long", "uint64_t t", "u64", "unsigned long long v", "u64 a"]
NARROW = ["s32 x", "int", "u64 a"]


def args(rng):
    callees = ["osSetTime", "func_8000A", "g"]
    protos = {}
    for c in callees:
        if rng.random() < .95:
            ps = ", ".join(rng.choice(WIDE if rng.random() < .8 else NARROW) for _ in range(rng.choice([1, 1, 2])))
            if rng.random() < .1:
                ps += ", ..."
            protos[c] = f"extern void {c}({ps});" if rng.random() < .5 else f"void {c}({ps});"
    where = {c: rng.choice("sssshb") for c in protos}
    header = "\n".join(p for c, p in protos.items() if where[c] in "hb")
    body, asm = [], []
    for _ in range(rng.randint(1, 3)):
        c = rng.choice(callees)
        kind = rng.random()
        if kind < .65:
            n = rng.choice([2, 2, 2, 2, 4, 3, 1])
            zero = ["0", "0x0", "0u", "00", "0x00UL", "x", "1"]
            lit = ["0", "0x10", "7", "3UL", "0u", "x", "0xFFu", "12L"]
            a = [rng.choice(zero if i % 2 == 0 else lit) for i in range(n)]
            body.append(f"    {c}({', '.join(a)});")
        elif kind < .7:
            body.append(f"    x = {c}(0, 0);")
        else:
            t = rng.choice(["t", "temp"])
            s1, s2 = rng.choice([("D_80000000", "D_80000004"), ("D_90", "D_94")])
            cast = rng.choice(["", "", "(u32) ", "(s32)"])
            lhs1 = rng.choice(["", "", "*(s32 *) &", "(*(u32 *) &"])
            end = ")" if lhs1.startswith("(*") else ""
            tail = "\n    use(t);" if rng.random() < .1 else ""
            body.append(f"    {t} = {cast}{c}();\n    {lhs1}{s1}{end} = {cast}{t};\n    {s2} = {cast}{t};{tail}")
            if rng.random() < .85:
                asm += [f"jal {c}", "nop", f"sw $v0, %lo({s1})($at)", rng.choice([f"sw $v1, %lo({s2})($at)", "nop"]), "/* c */ jr $ra", "foo:"]
    src = "\n".join(p for c, p in protos.items() if where[c] in "sb") + "\nvoid f(void) {\n    s32 t;\n" + "\n".join(body) + "\n}\n"
    return [src, "f" if rng.random() < .95 else "zz", header, "\n".join(asm) if rng.random() < .9 else ""]


FUNCTIONS = {"wide_pair_value.variants": args}
