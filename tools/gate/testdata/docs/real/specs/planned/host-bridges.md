# Host bridges

Status: signed off, not built
Item: `A-usage-model`
Crates: `sim-machine`, `sim-iface`, `sim-cli`
Read first: [usage model](usage.md), [external interfaces](external-interfaces.md),
[time and pacing](interface-time.md)

Host bridges connect a simulated interface to a host mechanism, so that firmware talks to real host tools: a terminal,
a TCP client, a network, or a USB stack (v3). A bridge is a Rust component named `<interface>-<host mechanism>` (for
example `uart-tcp` and `uart-pty`) and connected by name. One side of it runs in simulated time and one side on the
host.

```text
 firmware ── UART model ──► uart net ──► uart-tcp bridge ──► TCP client (host)
   (simulated time)                          │  ▲
                                             │  └── host data enters at synchronization points,
                                             │      stamped with simulated time, logged
                                             └───── simulation output is written at once, not logged
```

## Concepts
- Host-input inbox: where host data waits until the run loop reaches a synchronization point.
- Pacing: `SpeedLimit`, a factor between simulated and wall time; see [time and pacing](interface-time.md).
- USB-UART adapter model: the bridge samples and sends like the adapter of a real board.

## How it works
1. Host to simulation: host data enters only at synchronization points through the host-input inbox. It is stamped
   with that point's simulated time and logged. Replay feeds the log instead of the host.
2. Simulation to host: data is written to the host as soon as it is produced. It is not logged, because replay
   recomputes it.
3. Rate on the simulated side: the protocol's own speed in simulated time (UART bit rate, Ethernet link rate). The
   bridge buffers faster host data (configurable size, like the FIFO of a USB-UART adapter) and drops it only when the
   buffer is full, with a trace entry.
4. Real time: bridges run unpaced by default. `SpeedLimit` pacing (factor 1.0 or a chosen one) serves interactive use
   and host protocols with timeouts. Each bridge declares whether it needs pacing, and the CLI enables pacing when
   such a bridge is connected; the user can override it.

### Virtual COM
- Components: `uart-stdio` (CLI terminal, raw mode), `uart-tcp` (TCP server port), `uart-pty` (`/dev/pts/N` through
  `rustix`; Linux and macOS), and `uart-recorder` and `uart-driver` (in-process, for tests). On Windows, `uart-tcp`
  serves pyserial `socket://`; a real COM port would need a driver.
- The bridge plays the USB-UART adapter. It samples and sends with the host side's settings, and the firmware's UART
  sends as the firmware set it up. A mismatch gives framing errors or garbage, as on hardware.
- Host settings: `uart-pty` takes them from the PTY's termios, and a change is a logged host input. `uart-tcp` and
  `uart-stdio` take them from the bridge config, because a socket carries no line settings. The default is 115200 8N1.
  There is no "follow the firmware" mode.
- Flow control: RTS and CTS are pins on the bridge when the UART connects them. XON and XOFF pass through as data.

### Ethernet
- `eth-slirp` (default): a user-mode TCP/IP stack in the bridge (for example `smoltcp`) with NAT to the host and the
  internet, and port forwards to the MCU. It needs no privileges and runs on all platforms.
- `eth-pcap`: writes all frames to a pcap file. It is passive and combinable with the others.
- `eth-tap`: a TAP device, so that the MCU is a real host. It needs a one-time `CAP_NET_ADMIN` setup and runs on
  Linux.
- `eth-udp`: frames over UDP between simulator processes, only when needed.
- `eth-slirp` and `eth-tap` declare that they need pacing.

### USB
- `usb-ip` (primary): a USB/IP server (crate `usbip`, with a custom interface and endpoint handler that forwards URBs
  into the simulation). The server side needs no privileges, and the host OS's class drivers do the work. Linux
  `usbip attach` needs root; userspace and remote clients do not. It declares that it needs pacing.
- `usb-host`: a small hand-written test helper in simulated time (enumeration, CDC byte stream, HID report capture;
  MSC later). No Rust host-side class-driver crates exist.
- `usb-pcap`: an own writer of the USB link-type headers on `pcap-file`.

### Reused crates
- `eth-slirp` is `smoltcp` (link layer, ARP and IP), `ipstack` (flows to host sockets; tokio), and `dhcproto` (the
  single-lease DHCP server logic is own code), plus an own DNS forwarder and the port-forward config.
- `eth-pcap` and `usb-pcap` use `pcap-file`, `uart-pty` uses `rustix::pty`, and `usb-ip` uses `usbip`.
- The C `libslirp` bindings are not used (C and glib, stale bindings).
- tokio runs only in a bridge's own I/O thread, which feeds the host-input inbox at synchronization points.

## Limits
- No bridge crate exists yet.
- A real COM port on Windows needs a driver; `uart-tcp` is the Windows route.
- Bridge crates are not built; the host-input inbox for host pins is built (see
  [external interfaces](../architecture/external-interfaces.md)).

## Steps
1. Virtual COM bridges (v2 with the UART mechanism): move to the rustdoc of the bridge crate and to `docs/`.
2. Ethernet and USB bridges (v3): move to the same places.

## Decisions
- Host input enters only at synchronization points and is logged; simulation output is not logged. Why: replay
  recomputes the output and needs the input.
- Unpaced by default, with a per-bridge pacing declaration. Why: pacing is for interactive use and
  host protocols with timeouts.
- The bridge follows the host side's line settings, never the firmware's. Why: a USB-UART adapter does the same, and a
  mismatch must show as on hardware.
- `eth-slirp` is the default Ethernet bridge. Why: it needs no privileges and works on all platforms.
- `usb-ip` is the primary USB route. Why: the host OS's class drivers do the work without a Rust host stack.
- Own bridges on mature crates, not C `libslirp`. Why: `libslirp` bindings need C and glib and are stale.
