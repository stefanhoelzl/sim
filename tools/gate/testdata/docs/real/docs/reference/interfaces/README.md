# interfaces

The external interfaces between the simulated board and the outside world, as far as the code builds them. A model
author who writes a peripheral or a board component implements the interface that matches its connection.
An interface spec is the contract between the simulated board and the outside world: a terminal, a partner chip,
a host network, or an analog source. It defines the values that cross the interface and how each party behaves,
so that a model author can write either side without reading the other. The specs are protected spec data: a
change needs the human's approval, because both sides of an interface, and every model on it, depend on the same
contract. Each spec's header records its sign-off status.
The interfaces whose nets are not built (analog, SPI, I2C, CAN, USB, Ethernet and MDIO, and the UART nets) are in
[../../../specs/planned/interfaces/](../../../specs/planned/interfaces/README.md). The built part of the
mechanism is in [../../../specs/architecture/external-interfaces.md](../../../specs/architecture/external-interfaces.md).

## Files
- [pin.md](pin.md): digital and analog drives on a pin, and how the pin nets resolve them
- [uart.md](uart.md): the UART value types and the `decode` helper
