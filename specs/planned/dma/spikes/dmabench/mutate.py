"""Faults for run.py faults, by the diff read of feature 3e: patches the copy of the C model in the directory argv[1], so
that the environment's MUT names a fault and MUTAT the beat, pixel, or item at which it happens, counted from reset;
flip0 counts the beats of channel 0 alone."""
import pathlib,sys
d=pathlib.Path(sys.argv[1])
def sub(f,*ps):
    p=d/f;t=p.read_text()
    for a,b in ps:
        assert t.count(a)==1,(f,a,t.count(a)); t=t.replace(a,b)
    p.write_text(t)
sub("dma.c",
('#include "bench_board_internal.h"\n','''#include "bench_board_internal.h"
#include <stdlib.h>
#include <string.h>
static int mut(const char *n){const char*e=getenv("MUT");return e&&!strcmp(e,n);}
static uint64_t mutat(void){const char*e=getenv("MUTAT");return e?strtoull(e,0,0):0;}
static uint64_t nbeat;
'''),
('    if (bench_board_master_write(b, c->dst, size, value)) return 0;\n','''    nbeat++;
    if (mut("flip1") && nbeat == mutat()) value ^= 1;
    if (mut("flip61") && nbeat % 61 == 0) value ^= 1;
    static uint64_t n0; if (c == b->dma.channel) n0++;
    if (mut("flip0") && c == b->dma.channel && n0 == mutat()) value ^= 1;
    int skip = (mut("drop1") && nbeat == mutat()) || (mut("droplast") && !c->count) || (mut("dropper97") && nbeat % 97 == 0);
    if (mut("dropb1last") && !c->count && c->block==2048) skip = nbeat > 8224;
    if (!skip && bench_board_master_write(b, c->dst, size, value)) return 0;
'''),
('    c->dst = c->block_dst;\n','    c->dst = c->block_dst + (mut("wrapoff") ? beat_size(c) : 0);\n'),
('    c->next = words[3];\n','''    c->next = words[3];
    if (mut("listorder")) { uint32_t nn; if (!bench_board_master_read(b, c->next + 12u, 4, &nn)) c->next = nn; }
'''),
)
sub("dma_2d.c",('#include "bench_board_internal.h"\n','''#include "bench_board_internal.h"
#include <stdlib.h>
#include <string.h>
static int mut(const char *n){const char*e=getenv("MUT");return e&&!strcmp(e,n);}
static uint64_t mutat(void){const char*e=getenv("MUTAT");return e?strtoull(e,0,0):0;}
static uint64_t npix;
#define R (mut("round") ? 127u : 0u)
'''),
('(f.r * a + g.r * rest) / 255u, (f.g * a + g.g * rest) / 255u','(f.r * a + g.r * rest + R) / 255u, (f.g * a + g.g * rest + R) / 255u'),
('(f.b * a + g.b * rest) / 255u','(f.b * a + g.b * rest + R) / 255u'),
('''    if (u->pixel >= u->good || unit_value(b, u, &value) ||
        bench_board_master_write(''','''    npix++;
    int skip = (mut("drop1") && npix == mutat()) || (mut("droplast") && u->pixel + 1 == unit_pixels(u)) || (mut("dropper97") && npix % 97 == 0);
    int flip = (mut("flip1") && npix == mutat()) || (mut("flip61") && npix % 61 == 0);
    if (u->pixel >= u->good || unit_value(b, u, &value) || (value ^= (uint32_t)flip * 0x800u, !skip &&
        bench_board_master_write('''),
('unit_address(u, OUTPUT, u->pixel), size, value)) {','unit_address(u, OUTPUT, u->pixel), size, value))) {'))
sub("fifo.c",('    if (f->items == FIFO_ITEMS) f->flags |= FIFO_OVR;','    static uint64_t na; na++;\n    if (getenv("MUT") && !strcmp(getenv("MUT"),"loseitem") && na == strtoull(getenv("MUTAT"),0,0)) return;\n    if (f->items == FIFO_ITEMS) f->flags |= FIFO_OVR;'),
('#include "bench_board_internal.h"\n','#include "bench_board_internal.h"\n#include <stdlib.h>\n#include <string.h>\n'))
