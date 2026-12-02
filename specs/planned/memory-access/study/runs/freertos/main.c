/* Run 2's FreeRTOS program (../README.md): three tasks pass messages through two queues, as an RTOS application's
 * producer, worker, and consumer do. The producer (priority 1) sends a 16-byte message to `work`; the worker
 * (priority 2) wakes, checks it, and sends a 16-byte result to `done`; the consumer (priority 3) wakes and folds it
 * into a checksum. Each message so takes four switches: two by a send to a waiting higher-priority task, two when
 * the consumer and the worker block again. SysTick runs at 1 kHz. The window (BKPT #1 to #2, in the producer) holds
 * MESSAGES messages after WARMUP. */
#include <stdint.h>

#include "FreeRTOS.h"
#include "bench.h"
#include "study.h"
#include "queue.h"
#include "task.h"

#define WARMUP 100u
#define MESSAGES 2000u

typedef struct {
    uint32_t seq;
    uint32_t kind;
    uint32_t value;
    uint32_t check;
} message_t;

static QueueHandle_t work, done;
static volatile uint32_t received, checksum;

static void producer(void *arg) {
    (void)arg;
    for (uint32_t i = 0; i < WARMUP + MESSAGES; i++) {
        if (i == WARMUP) study_start();
        message_t m = {i, i & 3u, i * 2654435761u, 0};
        m.check = m.seq ^ m.kind ^ m.value;
        xQueueSend(work, &m, portMAX_DELAY);
    }
    study_stop();
    bench_printf("freertos received %u checksum %x\n", (unsigned)received, (unsigned)checksum);
    bench_exit(received == WARMUP + MESSAGES);
}

static void worker(void *arg) {
    (void)arg;
    for (;;) {
        message_t m;
        xQueueReceive(work, &m, portMAX_DELAY);
        if ((m.seq ^ m.kind ^ m.value) != m.check) bench_exit(0);
        message_t r = {m.seq, m.kind, m.value >> (m.kind * 8u), m.check + 1u};
        xQueueSend(done, &r, portMAX_DELAY);
    }
}

static void consumer(void *arg) {
    (void)arg;
    for (;;) {
        message_t r;
        xQueueReceive(done, &r, portMAX_DELAY);
        checksum = (checksum << 5 | checksum >> 27) ^ r.value ^ r.check;
        received = received + 1u;
    }
}

void vApplicationStackOverflowHook(TaskHandle_t task, char *name) {
    (void)task;
    (void)name;
    bench_exit(0);
}

int main(void) {
    work = xQueueCreate(4, sizeof(message_t));
    done = xQueueCreate(4, sizeof(message_t));
    xTaskCreate(producer, "producer", configMINIMAL_STACK_SIZE, NULL, 1, NULL);
    xTaskCreate(worker, "worker", configMINIMAL_STACK_SIZE, NULL, 2, NULL);
    xTaskCreate(consumer, "consumer", configMINIMAL_STACK_SIZE, NULL, 3, NULL);
    vTaskStartScheduler();
    return 1;
}
