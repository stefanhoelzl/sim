# Reference

Reference pages for people who build on the simulator. Each page covers one subject and lists its types and
rules.

## Files
- [cli.md](cli.md): the command line of each binary, its `--help` (generated)
- [supported-hardware.md](supported-hardware.md): every part of each board binary's machine, with its model,
  windows, and spec requirement counts (generated)
- [model/](model/README.md): writing a peripheral model: the `#[model]` module, its ports, its time, and its tests
- [interfaces/](interfaces/README.md): the external interfaces between the simulated board and the outside
  (UART, USB, Ethernet, I2C, SPI, CAN, analog, and pins)
