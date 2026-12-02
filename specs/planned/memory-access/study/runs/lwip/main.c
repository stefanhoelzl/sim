/* Run 2's lwIP program (../README.md): a TCP client and an echo server in one lwIP instance, over the loopback
 * interface, with the raw API and no OS. Each round the client writes CHUNK bytes; the server writes back what it
 * receives; the client checks the echo and sends the next chunk once all of it is back. The main loop delivers the
 * loopback's queue, runs the timeouts, and advances the time by 1 ms. The window (BKPT #1 to #2) holds ROUNDS rounds
 * after WARMUP. */
#include <stdint.h>

#include "bench.h"
#include "study.h"
#include "lwip/init.h"
#include "lwip/ip_addr.h"
#include "lwip/netif.h"
#include "lwip/tcp.h"
#include "lwip/timeouts.h"

#define PORT 7
#define CHUNK 1024u
#define WARMUP 20u
#define ROUNDS 400u

static uint32_t now_ms, rand_state = 1u;
static uint32_t rounds, echoed, failed;
static uint32_t chunk_words[CHUNK / 4u];
static const uint8_t *const chunk = (const uint8_t *)chunk_words;
static struct tcp_pcb *client;
static int connected;

u32_t sys_now(void) { return now_ms; }

unsigned lwip_study_rand(void) {
    rand_state = rand_state * 1103515245u + 12345u;
    return rand_state >> 16;
}

static err_t server_recv(void *arg, struct tcp_pcb *pcb, struct pbuf *p, err_t err) {
    (void)arg;
    if (p == NULL || err != ERR_OK) {
        if (p) pbuf_free(p);
        tcp_close(pcb);
        return ERR_OK;
    }
    for (struct pbuf *q = p; q; q = q->next) {
        if (tcp_write(pcb, q->payload, q->len, TCP_WRITE_FLAG_COPY) != ERR_OK) failed++;
    }
    tcp_recved(pcb, p->tot_len);
    pbuf_free(p);
    tcp_output(pcb);
    return ERR_OK;
}

static err_t server_accept(void *arg, struct tcp_pcb *pcb, err_t err) {
    (void)arg;
    if (err != ERR_OK || pcb == NULL) return ERR_VAL;
    tcp_recv(pcb, server_recv);
    return ERR_OK;
}

static err_t client_recv(void *arg, struct tcp_pcb *pcb, struct pbuf *p, err_t err) {
    (void)arg;
    if (p == NULL || err != ERR_OK) {
        failed++;
        if (p) pbuf_free(p);
        return ERR_OK;
    }
    for (struct pbuf *q = p; q; q = q->next) {
        const uint8_t *b = q->payload;
        for (u16_t i = 0; i < q->len; i += 64u) failed += b[i] != chunk[(echoed + i) % CHUNK];
        echoed += q->len;
    }
    tcp_recved(pcb, p->tot_len);
    pbuf_free(p);
    return ERR_OK;
}

static err_t client_connected(void *arg, struct tcp_pcb *pcb, err_t err) {
    (void)arg;
    (void)pcb;
    connected = err == ERR_OK;
    return ERR_OK;
}

static void send_chunk(uint32_t round) {
    for (uint32_t i = 0; i < CHUNK; i += 4u) {
        chunk_words[i / 4u] = (round << 16) ^ (i * 2654435761u);
    }
    if (tcp_write(client, chunk, CHUNK, TCP_WRITE_FLAG_COPY) != ERR_OK) failed++;
    tcp_output(client);
}

int main(void) {
    lwip_init();
    struct tcp_pcb *listener = tcp_new();
    tcp_bind(listener, IP_ADDR_ANY, PORT);
    listener = tcp_listen(listener);
    tcp_accept(listener, server_accept);

    ip_addr_t loopback;
    IP_ADDR4(&loopback, 127, 0, 0, 1);
    client = tcp_new();
    tcp_recv(client, client_recv);
    tcp_connect(client, &loopback, PORT, client_connected);

    uint32_t sent = 0;
    for (uint32_t step = 0; rounds < WARMUP + ROUNDS && step < 100000u; step++) {
        if (connected && echoed == sent * CHUNK) {  /* every chunk sent is back */
            rounds = sent;
            if (sent == WARMUP) study_start();
            if (sent < WARMUP + ROUNDS) send_chunk(sent++);
        }
        netif_poll_all();
        sys_check_timeouts();
        now_ms++;
    }
    study_stop();
    bench_printf("lwip rounds %u failed %u\n", (unsigned)rounds, (unsigned)failed);
    return rounds == WARMUP + ROUNDS && failed == 0 ? 0 : 1;
}
