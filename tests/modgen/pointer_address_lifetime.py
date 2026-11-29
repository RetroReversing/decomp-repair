"""Generators for pointer_address_lifetime: the module's test source (a global address loaded through a typed pointer in a call
argument, an earlier call with a dead pointer to stage the address in, #ifdef arms) with random mutations and headers."""
from modgen.common import mutate

SOURCE = """typedef unsigned int Word;
extern char state[];
extern Word *global_view;
extern Word records[];
void draw(Word *);
void use(void *);
void consume(Word);
void f(void) {
    Word *slot;
    {
        Word *view;
        view = global_view;
        draw(view);
    }
    use((void *)(*((void **) (state + 16))));
#ifdef PORT
    consume(1);
#else
    consume(2);
#endif
    slot = &records[0];
    consume(*slot);
}
"""
MUT = [("draw(view);", "draw(view);\n        consume(*slot);"), ("consume(2);", "consume(*slot);"), ("slot = &records[0];", "if (records[0]) slot = &records[0];"),
       ("    {\n", "    register_escape(&slot);\n    {\n"), ("    {\n", "    ESCAPE(slot);\n    {\n"), ("draw(view);", "BYPASS;\n        draw(view);"),
       ("        view = global_view;", "        if (records[0])\n            view = global_view;"),
       ("    use((void *)", "after:\n    use((void *)"), ("        view = global_view;", "        goto draw_label;\n        view = global_view;\n    draw_label:"),
       ("    use((void *)", "    char *state = (char *)records;\n    use((void *)"), ("    Word *slot;", "    const Word *slot;"), ("state + 16", "state + records[0]"),
       ("(*((void **) (state + 16)))", "(*(void **)state + 16)"), ("#ifdef PORT", "#if VERSION > 1"), ("#ifdef PORT", "#ifndef PORT"), ("#else", "#else junk"),
       ("#endif", "#endif x"), ("Word *view;", "Word *view; Word *other;"), ("state + 16", "state + 0x20"), ("use((void *)(*((void **) (state + 16))));", "use(*((Word **) (state + 16)));"),
       ("extern char state[];", "extern unsigned char state[];"), ("extern Word *global_view;", "extern struct S *global_view;"), ("Word *slot;", "Word *slot, *spare;"),
       ("draw(view);", "draw(view); draw(view);"), ("consume(*slot);", "consume(*slot); consume(*slot);"), ("void f(void) {", "void f(void) {\n#ifdef OTHER\n    consume(0);\n#endif"),
       ("slot = &records[0];", "slot = &records[1];")]
HEADERS = ["", "", "", "#define ESCAPE(x) register_escape(&(x))\n", "#define BYPASS goto after\n", "#include <stdint.h>\n", "#include <foo.h>\n", "#define draw2 draw\n",
           "#define M(x) x\n"]


def args(rng):
    src = mutate(rng, SOURCE, MUT, rounds=(0, 0, 1, 1, 2))
    if rng.random() < .1:
        src = rng.choice(["#define ESCAPE(x) register_escape(&(x))\n", "#define BYPASS goto after\n"]) + src
    if rng.random() < .04:
        src = src.replace("}", "", 1)
    return [src, "f" if rng.random() < .97 else "g", rng.choice(HEADERS)]


FUNCTIONS = {"pointer_address_lifetime.variants": args}
