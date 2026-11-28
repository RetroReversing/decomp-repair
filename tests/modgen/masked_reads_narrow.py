"""Generators for masked_reads_narrow (tests/module_diff.py): word locals read only masked, stepped or reset."""


def use(rng, v):
    if rng.random() < .65:
        return rng.choice([f"{v}++;", f"{v} += 2;", f"{v} = 0;", f"x = {v} & 0xFF;", f"foo({v} & 0xFFFF);", f"x = (u8){v};", f"y = (u16) {v};", f"{v}--;"])
    if rng.random() < .03:
        return rng.choice([f"x = {v} & 007;", f"{v} = 007;"])
    return rng.choice([
        f"{v} = {v} + 1;" if False else f"{v}++;", f"++{v};", f"{v} += 2;", f"{v} = 0;", f"{v} = 300;", f"{v} = 0x100;", f"{v}--;",
        f"x = {v} & 0xFF;", f"x = {v} & 255;", f"foo({v} & 0xFFFF);", f"x = ({v} & 0xFF) + 1;", f"x = (u8){v};", f"y = (u16) {v};",
        f"x = {v} & 7;", f"x = 1 + {v} & 0xFF;", f"p = &{v};", f"x = {v};", f"{v} = {v} & 0xFF;", f"if ({v} & 0xFFu) {{ x = 1; }}",
        f"return {v} & 0xff;", f"for ({v} = 0; {v} < 3; {v}++) {{ }}", f"else {v}++;",
    ])


def args(rng):
    decls = []
    names = rng.sample(["a", "b", "c"], rng.randint(1, 3))
    for n in names:
        decls.append(f"    {rng.choice(['s32', 'int', 'signed int', 'long', 'u32'])} {n};")
    lines = []
    for _ in range(rng.randint(2, 7)):
        lines.append("    " + use(rng, rng.choice(names)))
    pre = rng.choice(["", "", "#define X 1\n"]) if rng.random() < .1 else ""
    return [f"{pre}void f(int x) {{\n" + "\n".join(decls + lines) + "\n}\n", rng.choice(["f"] * 9 + ["g"])]


FUNCTIONS = {"masked_reads_narrow.variants": args}
