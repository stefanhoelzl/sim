# interfaces

The bus and analog interfaces that are signed off and not built. Each page defines the types, the time points, and
the rules of one interface, so that a model author can implement it once the nets exist. The mechanism that
carries them is in [../external-interfaces.md](../external-interfaces.md), [../interface-nets.md](../interface-nets.md),
and [../bus-behavior.md](../bus-behavior.md). The built interface pages, UART value types and pins, are in
[../../../docs/reference/interfaces/](../../../docs/reference/interfaces/README.md).

## Reading order
Read the [pin interface](../../../docs/reference/interfaces/pin.md) first, because the other interfaces drive pins.
Then read the interface you implement. [analog.md](analog.md) is independent of the bus interfaces.

## Files
- [analog.md](analog.md): voltages over time (`Waveform`)
- [pin.md](pin.md): the pin types that are not built: `Waveform` and `Pattern` drives, `Analog`, the `Pin` bundle
- [uart.md](uart.md): the UART nets, bundle, time points, and abort rules
- [spi.md](spi.md): SPI frames between a controller and targets
- [i2c.md](i2c.md): I2C steps, arbitration, and clock stretching
- [can.md](can.md): CAN and CAN FD frames, arbitration, and acknowledgment
- [usb.md](usb.md): USB transactions, bus states, and roles
- [ethernet.md](ethernet.md): Ethernet frames, the link, and the MDIO management bus
