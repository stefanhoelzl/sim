"""Run 3's program for runs.py (../README.md): Mbed TLS 4.3 with TF-PSA-Crypto at the corpus pin, our main.c, the
server's credentials, and our two configuration files.

The pin has no `framework` submodule, and TF-PSA-Crypto's two driver-wrapper files are generated from its templates by
a script that needs it (scripts/generate_driver_wrappers.py imports mbedtls_framework for the tree's root). This file
renders the same templates with the same input, the driver descriptions that driverlist.json lists, through jinja2,
into target/memory-access-runs/mbedtls-generated/. The generated configuration checks (tf_psa_crypto_config.c,
library/mbedtls_config.c, which only check a configuration) are not compiled; no other file includes them.
"""
import json, pathlib

GROUPS = [
    "A4-cipher=/(aes|gcm|ccm|cipher|cipher_wrap|block_cipher|psa_crypto_aead|psa_crypto_cipher|ctr_drbg|ctr)\\.[ch]$",
    "A5-hash=/(sha256|sha512|md|psa_crypto_hash|psa_crypto_mac|hmac_drbg|md_psa)\\.[ch]$",
    "A6-bignum=/(bignum\\w*|bn_mul|ecp\\w*|ecdsa|psa_crypto_ecp)\\.[ch]$",
    "tls=/library/(ssl_\\w+|mps_\\w+|debug)\\.[ch]$",
    "x509=/(x509\\w*|asn1\\w*|pk\\w*|oid|pem|base64)\\.[ch]$",
    "alloc=/(memory_buffer_alloc|platform|platform_util)\\.[ch]$",
    "psa_core=/(psa_crypto\\w*|psa_util\\w*|entropy\\w*|constant_time\\w*)\\.[ch]$",
    "app=/runs/(mbedtls|common)/",
    "libc=^\\?\\?$",
]


def generate(tf, out):
    """TF-PSA-Crypto's psa_crypto_driver_wrappers.h and psa_crypto_driver_wrappers_no_static.c into OUT."""
    import jinja2
    jsons = tf / "scripts/data_files/driver_jsons"
    drivers = [json.loads((jsons / f).read_text()) for f in json.loads((jsons / "driverlist.json").read_text())]
    templates = tf / "scripts/data_files/driver_templates"
    env = jinja2.Environment(loader=jinja2.FileSystemLoader(str(templates)), keep_trailing_newline=True)
    out.mkdir(parents=True, exist_ok=True)
    for name in ("psa_crypto_driver_wrappers.h.jinja", "psa_crypto_driver_wrappers_no_static.c.jinja"):
        (out / name[: -len(".jinja")]).write_text(env.get_template(name).render(drivers=drivers))


def mbedtls(source, here):
    s = source("mbedtls")
    tf = s / "tf-psa-crypto"
    gen = here.parents[4] / "target/memory-access-runs/mbedtls-generated"
    generate(tf, gen)
    skip = {"tf_psa_crypto_config.c", "mbedtls_config.c", "net_sockets.c", "timing.c", "psa_its_file.c"}
    upstream = [p for d in (tf / "core", tf / "drivers/builtin/src", tf / "extras", tf / "platform",
                            tf / "utilities", s / "library")
                for p in sorted(d.glob("*.c")) if p.name not in skip]
    upstream.append(gen / "psa_crypto_driver_wrappers_no_static.c")
    m = here / "mbedtls"
    incs = [m, gen, s / "include", tf / "include", tf / "drivers/builtin/include", tf / "drivers/pqcp/include",
            tf / "core", tf / "drivers/builtin/src", tf / "dispatch", tf / "extras", tf / "platform", tf / "utilities",
            s / "library"]
    defs = ['-DTF_PSA_CRYPTO_CONFIG_FILE="study_crypto_config.h"',
            '-DMBEDTLS_CONFIG_FILE="study_tls_config.h"']
    return ([m / "main.c", m / "credentials.c"], upstream, incs, defs,
            {"switch": [], "exceptions": [],
             "windows": {"total": "bkpt", "handshake": "handshake_begin:handshake_end",
                         "bulk": "bulk_begin:bulk_end"},
             "groups": GROUPS})
