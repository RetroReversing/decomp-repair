"""Generators for byte_copy_split_weight (tests/module_diff.py): a byte index loaded from `p[0xF]`, summed back with a table
byte and stored late through `(*(X))[K] = idx;`, plus the weight-only and shifted-base shapes."""


def args(rng):
    var = rng.choice(["idx", "i", "val"])
    k = rng.choice(["0xF", "15", "0x1", "7"])
    k2 = k if rng.random() < .85 else rng.choice(["0xE", "2"])
    cast = rng.choice(["(s8) ", "", "(u8) ", "(s32) "])
    decls = ["  u8 *p;", "  s32 " + var + ";", "  u8 **q;", "  u8 *table;"]
    if rng.random() < .3:
        decls.append("  register int n;")
    if rng.random() < .15:
        decls.append("  struct Foo *s = 0;")
    lines = ["void func_walk(void *arg0) {"] + decls
    if rng.random() < .2:
        lines.append("")
    lines.append(f"  {var} = {cast}p[{k}];")
    if rng.random() < .7:
        lines.append("  work();")
    sumline = rng.choice([
        f"  p[{k2}] = (u8) (((u8) {var}) + table[{var} * 8 + 4]);",
        f"p[{k2}] = (u8) (((u8) {var}) + table[({var} * 8) + 4]);",
        f"  p[{k2}] = (u8) (((u8) {var}) + 1);",
        f"  p[{k2}] = (u8) ({var} + 1);",
    ])
    lines.append(sumline)
    store = rng.choice([
        f"  (*(arg0 + 0x68))[{k}] = {var};",
        f"  (*(q))[0xF] = {var};",
        f"  (*(q))[{k}] = other;",
        f"  (*(q))[{k}] = 0;",
        f"  (*(arg0 + 0x68))[{k}] = {var};",
    ])
    lines.append(store)
    if rng.random() < .4:
        lines.append(rng.choice([f"  (*(q + 4))[2] = {var};", "  (*(r))[1] = NULL;", f"  x = base[({var} * 8) + 3];", f"  y = tbl[(i * 16) + 0x10] + tbl[(j * 4) + 1];", "  z = a[(b * 3) + 1];"]))
    if rng.random() < .1:
        lines.append("#define Q")
    lines.append("}")
    if rng.random() < .1:
        lines = [l.replace("idx", "idx_bc") for l in lines]
    return ["\n".join(lines) + "\n", rng.choice(["func_walk"] * 30 + ["none"])]


def shift_args(rng):
    return args(rng)


FUNCTIONS = {"byte_copy_split_weight.variants": args, "byte_copy_split_weight.variants_shift": shift_args}
