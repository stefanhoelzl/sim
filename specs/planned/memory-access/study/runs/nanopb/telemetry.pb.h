/* telemetry.proto's nanopb declarations, written by hand in the generator's form (telemetry.proto). */
#ifndef TELEMETRY_PB_H
#define TELEMETRY_PB_H

#include <pb.h>

typedef struct _Reading {
    uint32_t sensor_id;
    int32_t value;
    uint32_t timestamp;
} Reading;

typedef PB_BYTES_ARRAY_T(32) Telemetry_blob_t;
typedef struct _Telemetry {
    uint32_t device_id;
    uint64_t seq;
    char name[16];
    pb_size_t readings_count;
    Reading readings[8];
    pb_size_t samples_count;
    int32_t samples[16];
    Telemetry_blob_t blob;
    float battery;
    bool alarm;
} Telemetry;

#define Reading_FIELDLIST(X, a) \
X(a, STATIC,   SINGULAR, UINT32,   sensor_id,         1) \
X(a, STATIC,   SINGULAR, SINT32,   value,             2) \
X(a, STATIC,   SINGULAR, UINT32,   timestamp,         3)
#define Reading_CALLBACK NULL
#define Reading_DEFAULT NULL

#define Telemetry_FIELDLIST(X, a) \
X(a, STATIC,   SINGULAR, UINT32,   device_id,         1) \
X(a, STATIC,   SINGULAR, UINT64,   seq,               2) \
X(a, STATIC,   SINGULAR, STRING,   name,              3) \
X(a, STATIC,   REPEATED, MESSAGE,  readings,          4) \
X(a, STATIC,   REPEATED, INT32,    samples,           5) \
X(a, STATIC,   SINGULAR, BYTES,    blob,              6) \
X(a, STATIC,   SINGULAR, FLOAT,    battery,           7) \
X(a, STATIC,   SINGULAR, BOOL,     alarm,             8)
#define Telemetry_CALLBACK NULL
#define Telemetry_DEFAULT NULL
#define Telemetry_readings_MSGTYPE Reading

extern const pb_msgdesc_t Reading_msg;
extern const pb_msgdesc_t Telemetry_msg;
#define Reading_fields &Reading_msg
#define Telemetry_fields &Telemetry_msg

#endif
