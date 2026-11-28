"""Generators for loop_global_base (tests/module_diff.py): `G = P;` then loops reading P, with optional one-argument cast helpers."""


def args(rng):
    name = rng.choice(["f"] * 9 + ["g"])
    typ = rng.choice(["MapEntry", "struct Rec", "u16"])
    helper = f"static {typ} *h(u8 *a) {{ return ({typ} *) a; }}\n" if rng.random() < .6 else rng.choice(["", "static void pure(void) { }\n", "inline int cheap(int q) { return q; }\n"])
    decl_g = rng.choice(["extern ", ""]) + f"{typ} *D_800BFF04;\n"
    p = rng.choice(["entries", "p"])
    loops = []
    for _ in range(rng.randint(1, 3)):
        use = rng.choice([f"x = ({typ} *) ((i * 8) + (u8 *) {p});", f"x = ({typ} *) ((i * 8) + (u8 *){p});", f"y += {p}->a;", f"if ({p} == 0) break;", f"x = ({typ} *) ({p} + 4);"])
        extra = rng.choice(["", "", "pure();", "cheap(i);", "call(i);", f"{p} = {p} + 1;", "D_800BFF04 = 0;", f"{p}++;"])
        head = rng.choice(["for (i = 0; i < n; i++)", "while (n--)", "while (i < 3)"])
        loops.append(f"    {head} {{\n        {use}\n        {extra}\n    }}")
    mid = rng.choice(["", "    call();\n", f"    z = {p};\n"])
    src = (f"{helper}{decl_g}void {name}(s32 n) {{\n    {typ} *{p};\n    {typ} *x;\n    s32 i, y;\n    D_800BFF04 = {p};\n{mid}"
           + "\n".join(loops) + "\n}\n")
    if rng.random() < .05:
        src = src.replace("i, y;", "i, y; s32 base;")
    return [src, name if rng.random() < .95 else "h"]


FUNCTIONS = {"loop_global_base.variants": args}
