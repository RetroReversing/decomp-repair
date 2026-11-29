"""Generators for component_index_repairs: straight-line assignments with an expression-only load macro whose argument is the literal
1 or 2 and later reads `arr[1]` / `arr[2]` of the same component, a leading top-level assignment (the declaration anchor), and decoys
(unsafe macros, redefinitions, conditionals, loops, sizeof, other directives, mismatched components, calls into a goto)."""


def pick(rng, items):
    return rng.choice(items)


def stmt(rng, depth=0):
    r = rng.random()
    if r < .3:
        c = pick(rng, ["1", "2", "1", "3"])
        return f"{pick(rng, ['v', 'w', 'tab[0]', 'q'])} = {pick(rng, ['LOAD', 'LOAD', 'FETCH', 'PICK'])}({c});"
    if r < .6:
        return f"{pick(rng, ['v', 'w', 'u', 'r[0]'])} = {pick(rng, ['arr', 'vec', 'pos'])}[{pick(rng, ['1', '2', '1', '0'])}] {pick(rng, ['+ 1', '* 2', ''])};"
    if r < .7:
        return f"{pick(rng, ['v', 'w'])} = {pick(rng, ['arr', 'vec'])}[ {pick(rng, ['1', '2'])} ] + LOAD( {pick(rng, ['1', '2'])} );"
    if r < .78:
        return f"use(arr[{pick(rng, ['1', '2'])}]);"
    if r < .86 and depth < 2:
        return f"if ({pick(rng, ['n', 'v'])}) {{ " + " ".join(stmt(rng, depth + 1) for _ in range(rng.randint(1, 3))) + " }"
    if r < .9:
        return pick(rng, ["while (n) { n--; }", "n = sizeof(arr);", "for (n = 0; n < 3; n++) { v = LOAD(1); }", "goto end;", "end:;"])
    return pick(rng, ["step();", "n = n + 1;", "v = 0;"])


HEADERS_OK = ["#define LOAD(i) (tab[i])\n", "#define LOAD(i) tab[(i)]\n", "#define LOAD(i) (tab[i] + 1)\n",
              "#define LOAD(i) (tab[i])\n#define FETCH(i) LOAD(i)\n#define PICK(i) (vec[i] * 2)\n",
              "#define LOAD(i) (tab[i])\n#define FETCH(i) (LOAD(i) + 1)\n#define PICK(i) (vec[i])\n"]
HEADERS_BAD = ["#define LOAD(i) ({ tab[i]; })\n", "#define LOAD(i) (tab[i] ? 1 : 2)\n", "#define LOAD(i) (tab[i])\n#define LOAD(i) (vec[i])\n",
               "#define LOAD(i) tab[i]\n#ifdef X\n#endif\n", "#define LOAD(i) (tab[i)\n", "#define LOAD(i) \\\n  (tab[i])\n", "#define LOAD() 1\n",
               "#define LOAD(i) (sizeof(i))\n", "#define int long\n#define LOAD(i) (tab[i])\n", "#define LOAD(i) (tab[i] == 1)\n", "#define LOAD(i) (__LINE__)\n",
               "#define f 3\n#define LOAD(i) (tab[i])\n"]


def args(rng):
    body = " ".join(stmt(rng) for _ in range(rng.randint(2, 7)))
    lead = pick(rng, ["a = 1;", "a = 0;", "m = n;", "", "a = LOAD(1);"])
    src = f"void f(int n) {{\n int a, v, w, u, q, m; int tab[4]; int arr[4]; int vec[4]; int r[2];\n {lead} {body}\n}}\n"
    if rng.random() < .03:
        src = src.replace("}", "", 1)
    header = pick(rng, HEADERS_OK) if rng.random() < .88 else pick(rng, HEADERS_BAD)
    language = "c" if rng.random() < .95 else pick(rng, ["cpp", None])
    bits = 32 if rng.random() < .95 else pick(rng, [16, None])
    return [src, "f" if rng.random() < .97 else "g", header, language, bits]


def _variants(source, name, header, language, bits):
    from decomprepair import component_index_repairs as m
    return m.variants(source, name, header, language=language, int_bits=bits)


WRAPPERS = {"component_index_repairs.variants": _variants}
FUNCTIONS = {"component_index_repairs.variants": args}
