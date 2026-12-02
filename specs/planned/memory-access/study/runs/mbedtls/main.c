/* Run 3's Mbed TLS program (../README.md): a TLS 1.3 client and server in one image, over a memory transport of two
 * byte rings. Before the window: the heap, PSA Crypto, the server's key and certificate parsed, both contexts set up.
 * In the window: one handshake (ECDHE on secp256r1, the server's ECDSA P-256 certificate verified by the client,
 * TLS_AES_128_GCM_SHA256), then 4 KB of application data from client to server, read back and checked. The phases
 * are apart: the markers handshake_begin to handshake_end and bulk_begin to bulk_end are the windows of
 * access-counts.so's window=pc; BKPT #1 and #2 (study_start, study_stop) hold both. */
#include <stdint.h>
#include <stddef.h>
#include <string.h>

#include "bench.h"
#include "mbedtls/memory_buffer_alloc.h"
#include "mbedtls/platform.h"
#include "mbedtls/ssl.h"
#include "mbedtls/x509_crt.h"
#include "psa/crypto.h"
#include "study.h"

#define DATA 4096u
#define RING 16384u

extern const unsigned char server_key[], server_cert[];
extern const unsigned int server_key_len, server_cert_len;

static unsigned char heap[96 * 1024];

/* The entropy source: a fixed generator, so that every run makes the same keys. */
static uint32_t entropy_state = 0x2545F491u;

int mbedtls_platform_get_entropy(psa_driver_get_entropy_flags_t flags, size_t *estimate_bits, unsigned char *output,
                                 size_t output_size) {
    if (flags != 0) return PSA_ERROR_NOT_SUPPORTED;
    for (size_t i = 0; i < output_size; i++) {
        entropy_state ^= entropy_state << 13;
        entropy_state ^= entropy_state >> 17;
        entropy_state ^= entropy_state << 5;
        output[i] = (unsigned char)entropy_state;
    }
    *estimate_bits = 8 * output_size;
    return 0;
}

/* The C library's system calls that Mbed TLS's platform defaults reach (calloc, exit) before
 * mbedtls_memory_buffer_alloc_init replaces the allocator: no heap of the C library's, and an exit is a failure. */
void *_sbrk(ptrdiff_t increment) {
    (void)increment;
    return (void *)-1;
}

void _exit(int status) {
    (void)status;
    bench_exit(0);
}

/* The transport: one ring per direction. */
typedef struct {
    unsigned char b[RING];
    uint32_t head, tail; /* written, read: free-running */
} ring_t;

static ring_t to_server, to_client;

typedef struct {
    ring_t *out, *in;
} link_t;

static int link_send(void *ctx, const unsigned char *buf, size_t len) {
    ring_t *r = ((link_t *)ctx)->out;
    size_t room = RING - (r->head - r->tail), n = len < room ? len : room;
    if (n == 0) return MBEDTLS_ERR_SSL_WANT_WRITE;
    for (size_t i = 0; i < n; i++) r->b[(r->head + i) % RING] = buf[i];
    r->head += n;
    return (int)n;
}

static int link_recv(void *ctx, unsigned char *buf, size_t len) {
    ring_t *r = ((link_t *)ctx)->in;
    size_t have = r->head - r->tail, n = len < have ? len : have;
    if (n == 0) return MBEDTLS_ERR_SSL_WANT_READ;
    for (size_t i = 0; i < n; i++) buf[i] = r->b[(r->tail + i) % RING];
    r->tail += n;
    return (int)n;
}

/* The phases' markers: functions of their own, each called once (noipa: never merged or inlined). */
__attribute__((noipa)) void handshake_begin(void) { __asm volatile("" ::: "memory"); }
__attribute__((noipa)) void handshake_end(void) { __asm volatile("nop" ::: "memory"); }
__attribute__((noipa)) void bulk_begin(void) { __asm volatile("nop\n nop" ::: "memory"); }
__attribute__((noipa)) void bulk_end(void) { __asm volatile("nop\n nop\n nop" ::: "memory"); }

static const int suites[] = {MBEDTLS_TLS1_3_AES_128_GCM_SHA256, 0};
static const uint16_t groups[] = {MBEDTLS_SSL_IANA_TLS_GROUP_SECP256R1, MBEDTLS_SSL_IANA_TLS_GROUP_NONE};

static void configure(mbedtls_ssl_config *conf, int endpoint) {
    mbedtls_ssl_config_init(conf);
    if (mbedtls_ssl_config_defaults(conf, endpoint, MBEDTLS_SSL_TRANSPORT_STREAM, MBEDTLS_SSL_PRESET_DEFAULT))
        bench_exit(0);
    mbedtls_ssl_conf_min_tls_version(conf, MBEDTLS_SSL_VERSION_TLS1_3);
    mbedtls_ssl_conf_max_tls_version(conf, MBEDTLS_SSL_VERSION_TLS1_3);
    mbedtls_ssl_conf_ciphersuites(conf, suites);
    mbedtls_ssl_conf_groups(conf, groups);
}

static unsigned char sent[DATA], got[DATA];

int main(void) {
    mbedtls_memory_buffer_alloc_init(heap, sizeof heap);
    if (psa_crypto_init() != PSA_SUCCESS) return 1;

    mbedtls_x509_crt cert;
    mbedtls_pk_context key;
    mbedtls_x509_crt_init(&cert);
    mbedtls_pk_init(&key);
    if (mbedtls_x509_crt_parse_der(&cert, server_cert, server_cert_len)) return 2;
    if (mbedtls_pk_parse_key(&key, server_key, server_key_len, NULL, 0)) return 3;

    mbedtls_ssl_config client_conf, server_conf;
    configure(&client_conf, MBEDTLS_SSL_IS_CLIENT);
    mbedtls_ssl_conf_authmode(&client_conf, MBEDTLS_SSL_VERIFY_REQUIRED);
    mbedtls_ssl_conf_ca_chain(&client_conf, &cert, NULL);
    configure(&server_conf, MBEDTLS_SSL_IS_SERVER);
    if (mbedtls_ssl_conf_own_cert(&server_conf, &cert, &key)) return 4;

    mbedtls_ssl_context client, server;
    static link_t client_link = {&to_server, &to_client}, server_link = {&to_client, &to_server};
    mbedtls_ssl_init(&client);
    mbedtls_ssl_init(&server);
    if (mbedtls_ssl_setup(&client, &client_conf) || mbedtls_ssl_setup(&server, &server_conf)) return 5;
    if (mbedtls_ssl_set_hostname(&client, "study-server")) return 6;
    mbedtls_ssl_set_bio(&client, &client_link, link_send, link_recv, NULL);
    mbedtls_ssl_set_bio(&server, &server_link, link_send, link_recv, NULL);
    for (uint32_t i = 0; i < DATA; i++) sent[i] = (unsigned char)(i * 7u + (i >> 8));

    study_start();
    handshake_begin();
    int c = 1, s = 1;
    for (int step = 0; (c || s) && step < 1000; step++) {
        if (c) {
            c = mbedtls_ssl_handshake(&client);
            if (c && c != MBEDTLS_ERR_SSL_WANT_READ && c != MBEDTLS_ERR_SSL_WANT_WRITE) break;
        }
        if (s) {
            s = mbedtls_ssl_handshake(&server);
            if (s && s != MBEDTLS_ERR_SSL_WANT_READ && s != MBEDTLS_ERR_SSL_WANT_WRITE) break;
        }
    }
    handshake_end();
    if (c || s) {
        study_stop();
        bench_printf("mbedtls handshake failed: client -0x%x server -0x%x\n", (unsigned)-c, (unsigned)-s);
        return 7;
    }

    bulk_begin();
    size_t written = 0, read = 0;
    for (int step = 0; read < DATA && step < 1000; step++) {
        if (written < DATA) {
            int n = mbedtls_ssl_write(&client, sent + written, DATA - written);
            if (n > 0) written += (size_t)n;
            else if (n != MBEDTLS_ERR_SSL_WANT_READ && n != MBEDTLS_ERR_SSL_WANT_WRITE) break;
        }
        int n = mbedtls_ssl_read(&server, got + read, DATA - read);
        if (n > 0) read += (size_t)n;
        else if (n != MBEDTLS_ERR_SSL_WANT_READ && n != MBEDTLS_ERR_SSL_WANT_WRITE) break;
    }
    bulk_end();
    study_stop();

    int same = read == DATA && memcmp(sent, got, DATA) == 0;
    bench_printf("mbedtls %s %s read %u same %d\n", mbedtls_ssl_get_version(&client),
                 mbedtls_ssl_get_ciphersuite(&client), (unsigned)read, same);
    return same ? 0 : 8;
}
