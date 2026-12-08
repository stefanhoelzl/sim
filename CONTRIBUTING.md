# License and contributions

Copyright (C) 2026 Stefan Hoelzl.

The simulator and the driver-module firmware in `hardware/fw/` are free software: you can redistribute them and modify
them under the terms of the GNU Affero General Public License, version 3 or (at your option) any later version, as the
Free Software Foundation publishes it. The full text is in [LICENSE](LICENSE). The SPDX identifier of every crate is
`AGPL-3.0-or-later`.

They come without any warranty, without even the implied warranty of merchantability or fitness for a particular
purpose; the license gives the details.

## Commercial license
The copyright holder can license the project under other terms as well, for example for use in a closed-source
product. Ask the copyright holder for a commercial license.

## Contributions
The copyright holder accepts a contribution only under these terms, which the contributor agrees to by submitting it:

1. The contributor grants the copyright holder a perpetual, worldwide, non-exclusive, royalty-free, irrevocable license
   to use, copy, modify, and distribute the contribution, and to license it to others under any terms, the
   `AGPL-3.0-or-later` and closed-source commercial licenses included.
2. The contributor has the right to grant that license: the contribution is the contributor's own work, or the work of
   an employer that permits the contribution.
3. The project itself receives the contribution under `AGPL-3.0-or-later`.

## Code from other sources
Code ported or copied into the project comes only from sources under a permissive license (MIT, Apache-2.0, BSD,
ISC, or Zlib) and keeps its notice. Code under the GPL, LGPL, AGPL, or another copyleft license never enters the
project's own crates, because the commercial license can't cover it. A dependency is a separate case: the
`deny.toml` files decide which dependency licenses the crates may use.
