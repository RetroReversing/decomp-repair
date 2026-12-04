"""Generators for array_cursor_counter (tests/module_diff.py): loops walking pointers through global arrays, with every kind of use."""
HEADER = '''typedef struct { short x; short y; short z; short w; } Out;
typedef struct { short x; short y; unsigned char r; unsigned char g; int kind; } Item;
extern Item *gItem;
extern Item gPool[];
extern Out gOut[];
extern unsigned char gColour[];
'''
PTRS = [("Out", "pos", "gOut"), ("unsigned char", "colour", "gColour"), ("Item", "it", "gPool"), ("Out", "q", "gOut")]
HEADERS = [HEADER, HEADER.replace("gOut[]", "gOut[4]"), HEADER.replace("extern Out gOut[];\n", ""), HEADER.replace("unsigned char gColour", "char gColour")]


def uses(rng, el, p):
    base = ["use({p});", "{p}++;", "{p}--;", "++{p};", "{p} += 2;", "{p} -= 1;", "{p}[0].x = 1;", "{p}[1].x = 2;", "{p}->x = 3;",
            "(*{p}).y = 3;", "*{p} = 4;", "*{p}++ = 5;", "*({p}++) = 6;", "(*{p}++).y = 1;", "x = {p}++->x;", "x = *{p}--;", "{p}[n + 1] = 7;",
            "use(&{p});", "x = sizeof({p});", "{p} = 0;", "{p} = other;", "x = {p} - gOut;", "if (x) {p}++;", "else {p}++;", "x = {p}[{p}[0]];",
            "{p} = {p} + 1;", "{p} = {p} - 1;", "{p}++, x++;", "x = (*{p}).z;"]
    return rng.choice(base).format(p=p)


def args(rng):
    name = rng.choice(["emit"] * 14 + ["Foo::emit", "nothing"])
    count = rng.randint(1, 3)
    chosen = rng.sample(PTRS, count)
    decl, init = [], []
    for el, p, arr in chosen:
        k = rng.random()
        if k < .4:
            decl.append(f"    {el} *{p};")
            init.append(rng.choice([f"    {p} = {arr};", f"    {p} = &{arr}[0];", f"    {p} = ({el} *){arr};", f"    {p} = gOther;", f"    {p} = {arr} + 1;"]) if rng.random() < .93 else "")
        elif k < .85:
            decl.append(f"    {el} *{p} = {rng.choice([arr, '&' + arr + '[0]', '(' + el + ' *)' + arr, arr, 'other', arr + ' + 1'])};")
        else:
            decl.append(f"    {el}  *  {p} ;")
    body = []
    for el, p, arr in chosen:
        for _ in range(rng.randint(1, 4)):
            body.append("        " + uses(rng, el, p))
    # make a step likely
    for el, p, arr in chosen:
        if rng.random() < .85:
            body.insert(rng.randint(0, len(body)), "        " + rng.choice([f"{p}++;", f"*{p}++ = 1;", f"{p} += 2;", f"{p}[0].x = {p}->y; {p}++;"]))
    loop = rng.choice(["for (i = 0; i != 500; i++) {", "while (n--) {", "do {", "while (1) {"])
    tail = "    } while (n);" if loop == "do {" else "    }"
    src = (f"void {name}(int n)\n{{\n    int i, x;\n" + "\n".join(decl) + "\n" + "\n".join(init) + f"\n    {loop}\n" + "\n".join(body) + f"\n{tail}\n}}\n")
    if rng.random() < .05:
        src = src.replace("    int i, x;\n", "    int i, x;\n    int pos_index;\n")
    if rng.random() < .05:
        src = src.replace("for (", "if (").replace("while (n--) {", "if (n) {").replace("do {", "{").replace("while (1) {", "{")
    if rng.random() < .1:
        src = src.replace(";", ";  /* c */", 2)
    return [rng.choice(HEADERS) + "\n" + src, name if rng.random() < .96 else "g", rng.choice(["", HEADERS[0], HEADERS[1]])]


FUNCTIONS = {"array_cursor_counter.variants": args}
