"""Generators for loaded_byte_repairs.variants: `tab[i] += tab[i] >> k;` / `tab[i] += (tab[i] * tab2[j]) / d;` on extern byte arrays."""

HEADERS = ["typedef unsigned char u8;\ntypedef signed char s8;\ntypedef int s32;\n", "typedef unsigned char u8;\n", "", "typedef char u8;\n",
           "typedef unsigned char u8;\n#define tab 3\n", "typedef unsigned char u8;\ntypedef unsigned char u8;\n"]


def site(rng, arrays, idx):
    root = rng.choice(arrays)
    i = rng.choice(idx)
    lhs = rng.choice([f"{root}[{i}]", f"{root} [ {i} ]", f"{root}[{i} ]"])
    kind = rng.random()
    if kind < .45:
        rhs = f"{lhs} >> {rng.choice(['1', '3', '7', '2', '4', '1', '8', '0', '99999999999999999999999999999999999999999'])}"
        rhs = rng.choice([rhs, rhs.replace(" >> ", ">>")])
    elif kind < .85:
        other = rng.choice(arrays)
        j = rng.choice(idx + ["3", "12"])
        rhs = f"({lhs} * {other}[{j}]) / {rng.choice(['255', '2', '0', '2147483647', '2147483648', '3'])}"
    else:
        rhs = rng.choice([f"{lhs} + 1", f"{i}", f"{lhs} >> 2 | 1", f"(({lhs}) * 2) / 4"])
    lead = rng.choice(["    ", "    ", "    x = 1; "])
    return f"{lead}{lhs} += {rhs};"


def source(rng):
    arrays = ["tab", "tab2", "wt"]
    idx = rng.sample(["i", "j", "k", "n"], 3)
    decls = []
    for n in idx:
        decls.append(rng.choice([f"    s32 {n};"] * 30 + [f"    int {n}, extra;", f"    u8 {n};", f"    volatile int {n};", f"    s32 *{n};"]))
    if rng.random() < .15:
        decls.append(f"    u8 {rng.choice(arrays)}[3];")
    sites = [site(rng, arrays, idx) for _ in range(rng.randint(1, 4))]
    if rng.random() < .1:
        sites.insert(0, "    if (a) {")
        sites.append("    }")
    ext = "".join(f"extern {rng.choice(['u8'] * 8 + ['unsigned char', 's8', 'const u8'])} {a}[{rng.choice(['', '16', ' 8 '])}];\n" for a in arrays if rng.random() < .85)
    if rng.random() < .1:
        ext += f"extern u8 {arrays[0]}[4];\n"
    return ext + "void f(int a) {\n" + "\n".join(decls) + "\n" + "\n".join(sites) + "\n}\n"


def args(rng):
    return [source(rng), rng.choice(["f"] * 19 + ["g"]), HEADERS[0] if rng.random() < .75 else rng.choice(HEADERS), rng.choice(["mips"] * 12 + ["ppc", None, "x86", "bogus"])]


FUNCTIONS = {"loaded_byte_repairs.variants": args}
