"""ngspice, KiCad's library of it, in processes of its own: it holds one circuit at a time."""

import ctypes
import functools
import multiprocessing
import multiprocessing.pool
import os
import tempfile

import cache

KICAD = cache.KICAD / "shared"
SEND = ctypes.CFUNCTYPE(ctypes.c_int, ctypes.c_char_p, ctypes.c_int, ctypes.c_void_p)
EXIT = ctypes.CFUNCTYPE(ctypes.c_int, ctypes.c_int, ctypes.c_bool, ctypes.c_bool, ctypes.c_int, ctypes.c_void_p)
_said: list[str] = []


class Vector(ctypes.Structure):
    """ngspice's `vector_info`."""

    _fields_ = (
        ("name", ctypes.c_char_p),
        ("type", ctypes.c_int),
        ("flags", ctypes.c_short),
        ("real", ctypes.POINTER(ctypes.c_double)),
        ("complex", ctypes.c_void_p),
        ("length", ctypes.c_int),
    )


@SEND
def _send(text: bytes, _id: int, _user: int | None) -> int:
    _said.append(text.decode(errors="replace"))
    return 0


@EXIT
def _exit(*_args: object) -> int:
    return 0


@functools.cache
def _library() -> ctypes.CDLL:
    os.environ.setdefault("SPICE_LIB_DIR", str(KICAD / "share/ngspice"))
    ng = ctypes.CDLL(str(KICAD / "lib/libngspice.so"))
    ng.ngSpice_Init(_send, None, _exit, None, None, None, None)
    ng.ngGet_Vec_Info.restype = ctypes.POINTER(Vector)
    return ng


def run(netlist: str, names: tuple[str, ...]) -> dict[str, list[float]]:
    """Runs a netlist with its analysis; returns the named nodes' voltages and the time.

    Raises:
        RuntimeError: ngspice gave no result.

    """
    ng = _library()
    _said.clear()
    with tempfile.NamedTemporaryFile("w", suffix=".cir") as file:
        file.write(netlist)
        file.flush()
        for command in ("destroy all", f"source {file.name}", "run"):
            ng.ngSpice_Command(command.encode())
    out: dict[str, list[float]] = {}
    for name in ("time", *names):
        info = ng.ngGet_Vec_Info(name.encode())
        if not info:
            msg = "\n".join(["ngspice gave no result:", *_said[-12:]])
            raise RuntimeError(msg)
        out[name] = info.contents.real[: info.contents.length]
    ng.ngSpice_Command(b"remcirc")
    return out


def pool() -> multiprocessing.pool.Pool:
    """The processes the runs are spread over: one for each core this process may use. Each run is a process's own,
    so their number changes no result.
    """
    return multiprocessing.get_context("spawn").Pool(os.process_cpu_count())
