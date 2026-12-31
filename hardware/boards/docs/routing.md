# Routing rules

Read first: [guidelines.md](guidelines.md). Code: `lib/src/place.py` and the modules it runs (`front.py`, `bus.py`,
`room.py`, `river.py`, `bends.py`, `below.py`, `around.py`, `layouts.py`). `build/` is the built board's, in its folder
`hardware/boards/<name>/`.

The spec of the router, which is [guideline S-5](guidelines.md#steps): what it gets, what it lays, and the rules it
follows, in the order it applies them. The aim: every pin assignment that keeps its part of the rules gives a complete
board in one pass. The human decides these rules. [Why everything is routable](#why-everything-is-routable) says what
the aim rests on, [Where the code differs](#where-the-code-differs) what the code does otherwise, and [Open](#open)
what no rule settles yet.

```text
 pins ─► rows ─► testers ─► blocks ─► bus round the board ─► lines ─► hops ─► checks
```

Each name is a step of the one run. The pin assignment (`pins`) comes in. The rows in front of the target's sides are
worked out, with the places where the lines out of order come up. Then each tester gets its place, in front of the
middle of its stretch or aside from it where the rows need its room, and the blocks are laid down. The bus round the
board is laid, then the lines from the testers to the rows, one by one. What is left goes to a plane or over a hop.
KiCad checks the board; a warning stops the build like an error.

```text
 mm from the board's middle, straight out of a side of the target, through a tester in front of it (the STM32U585's)

 0           11.3   13.8                                    26.4           41.6  42.6        49.7
 │  target   │ caps │       row, then lines: 12.6 mm        │    tester    │     │   lanes   │ edge
 └───────────┴──────┴───────────────────────────────────────┴──────────────┴─────┴───────────┘
```

`caps` are the capacitors of the target's supply pins (R-19), `lanes` the bus round the board (R-31). Beside a
tester, the room for a row and its lines reaches from 13.8 mm out to the lanes.

## Terms
| Term | Meaning |
|---|---|
| target, tester | the chip the board is for; an RP2350B, the master or a slave |
| side | one of the target's four sides, with its pins |
| line | the track from a target pin to its tester pin, as the pin assignment pairs them; a circuit's control pins have lines too |
| circuit | the parts of a pin's classes, between the target pin and its tester pins |
| plain line | a line with no part on it |
| row | all that stands in front of one side: its circuits and its plain lines |
| stretch | the uninterrupted run of target pins that one tester serves; also the run of a tester's pins that have lines |
| bus | the lines of an uninterrupted run of pins on one side of a tester, which leave the tester together |
| beginning | where a line's copper at the target ends outermost: the end of its way out of the pin, or of its circuit's line; of a line out of order, the via at which it comes up at its place in the bus (R-36) |
| ring | the room one line takes beside another on the grid: 0.25 mm along it, 0.28 mm slantwise |
| block | a chip with its surroundings, drawn once and placed as a whole: a tester, the USB socket, the clock |
| hop | a piece of a net on the bottom layer, between two vias |
| out of order | a pin that the pin assignment could not put in order |

## Input and output
- **R-1** Input: the pin assignment (`build/pins.json`), the circuit, the layout of each class and block
  (`lib/src/layouts/`), and the layout hints (`build/hints.json`). No place and no way is given by hand.
- **R-2** Output: the board (`build/kicad/<board>.kicad_pcb`), with every part placed and every net joined; or the
  first fault, by name.
- **R-3** The same input gives the same board.

## Order
What the pin assignment gives the router.
- **R-4** Every target pin that gets a track is in the pin assignment: a signal pin with its tester pin, and a switched
  supply (VBAT, VDDA, VDDIO2, VDDUSB, VDD) with the pad its switch stands at and the tester pins of its controls. VDD's
  switch stands at no pad, since VDD reaches the target through its island: its controls are the outermost pins of
  a tester, at an end of the tester's stretch, and its block stands beside that tester (R-20). The switch of another
  supply stands the same way where its side of the target has no room for it; its rail runs to its pins as a rail
  with pins on several sides does (R-11). Every other
  supply pin goes to its plane or its rail (R-35, R-36). Everything that is joined to such a pin is part of the pin
  assignment and of the pin's circuit: each part stands in the circuit's layout in the row (R-20), and each of the
  circuit's lines to a tester is a line of the pin assignment. So the switch of a supply for a signal pin (5 V for
  PA9) stands in that pin's circuit, with its control on the tester pin beside the pin's line. A part of a line that
  stands in no layout is a fault.
- **R-5** Each tester serves one stretch of the target's pins. The stretches follow each other round the target, in the
  order the testers stand round it, the master first. The stretches are about even, so that the testers stand all
  round the target: each covers 88 % of an even share of the target's pins at least.
- **R-6** Along a stretch, with the target's pins rising, the tester's pins fall from GPIO47 toward GPIO0, and never go
  on past GPIO0 to GPIO47. So the first line of a stretch is the first at both chips, and the last the last.
- **R-7** A circuit's control pins are the tester pins right beside its line.
- **R-8** A pin that can't keep R-5 and R-6 is out of order: its line crosses others to its place in the bus (R-36).
  The pin assignment names these pins and keeps what they cost as little as it can: the two vias of a crossing first,
  then the lines it passes under. The lines out of order keep an order of their own, like the others: they lie on one
  layer too, and where one breaks that order it is in the way of the others. Against that it weighs how much wider
  than a side of the target is what stands there (R-22): a millimetre as much as two crossings. The place may lie
  anywhere in its tester's stretch.
- **R-9** SYNC and TRIG are GPIO16 and GPIO17 of every tester. They, the slaves' SWD, and the clocks are no lines of a
  stretch: they run in the bus round the board (R-31).

## Layers
- **R-10** Top layer: every line and every circuit. Inner layer 1: ground. Inner layer 2: 3.3 V, and VDD as an island
  under the target, which reaches out to each of VDD's vias straight beside it. Bottom layer: the bus round the
  board (R-31), hops, and the few longer ways of R-11.
- **R-11** A hop is at most 10 mm long. A way goes down as seldom as it can: between two things it has to cross that
  lie less than 10 mm apart, it stays on the bottom layer. Longer ways on the bottom layer: a line out of order whose
  place in the bus lies further off (R-36); a rail with pins on several sides of the target (VDD11, VDDIO2); and a
  supply that has no plane (the 5 V, R-34).
- **R-12** A line's track is 0.127 mm wide, a supply's 0.15 mm from end to end, which fits between the target's pins; a
  layout may draw a supply's wider. A piece between two pins of the target that has no room for it is a line's width.
  Every track keeps 0.1 mm from other copper. A via is 0.45 mm wide with a hole of 0.2 mm.
  A line between a tester and the target lies on the points of a grid of 0.05 mm, in pieces of 45 degrees. Two such
  lines side by side lie 0.25 mm apart along the grid and 0.28 mm slantwise (a ring). The ways out of the pins in a
  row, and the lines of a bus where they leave a tester, lie 0.277 mm apart. No track passes between two pads of one
  part, whatever room they leave: between the middles of a part's pads lies a wall. The exception is a target with two
  rows of pads: an inner pad's own line runs straight out between the two outer pads beside it, and an outer supply
  pad's line runs straight in to its via the same way. A chip with more than 40 pins
  keeps 0.5 mm inside its pads' middles free, for the vias under it. What a layout draws between pads stays.
- **R-13** No bend is sharper than 45 degrees, on either layer, wherever the copper beside leaves the room to cut
  the corner.

## Placement
- **R-14** The target lies in the board's middle.
- **R-15** A tester stands in front of the middle of its stretch: where the line from the board's middle through the
  stretch's middle pin meets the square 34 mm round the middle. It is turned so that the middle of its pins with
  lines faces the target's middle; its longest run of pins without a line faces away. Where a row needs the room
  the tester stands in, the tester makes way, as little aside from its place as it can: along that square, round its
  corners too, up to 8 mm nearer the target, or up to 5 mm further out, where the bus round the board gives way (R-31).
  All testers find their places together, and each turns to the target again. The room is free when nothing of a row
  lies in the tester's block, the next tester's block is 3 mm away at least, and each of the tester's lines, as it
  leaves the tester (R-26), keeps from everything in the rows a ring for each line that lies between the two in the
  order of the pins (R-29), the lines of the other testers too.
- **R-16** A tester is a block. Each of its supply capacitors stands straight in front of its supply pin. SYNC, TRIG,
  SWD, and the clock go down at a via at their pin and leave under the chip on the bottom layer; they end at the
  tester's back, where the bus meets them (R-31).
- **R-17** The USB socket's block stands at the board's edge that the master's back looks at, toward the nearer
  corner, as far as the corner's hole lets it. The clock's block stands right at that edge, beside the socket
  toward the master, turned so that its lines set out the way the bus runs; where it finds no room there, the socket
  makes way along the edge. Each mounting hole in a corner keeps
  3.5 mm round it free.
- **R-17a** A net that is to be probed (ground, 3.3 V, 5 V, VDD, the target's SWD lines at the master) has a bare
  pad of 1.5 mm: at the nearest place to the part that gives the net, or to its tester's pin, that is clear of
  every part, track, and via by 1 mm; a pad of VDD where VDD's island reaches it. It is joined like any net that
  is left (R-35 to R-37). The silkscreen names it.

## Layouts
- **R-18** A layout draws a circuit or a block once, as a small KiCad board that passes the board's rules alone. A
  circuit's inputs lie on its edge toward the target, in the order of the target's pins. Its outputs lie on the edge
  across, in the order of their tester pins. An open end of a track is an exit, on its layer. A via on a net that a
  block gives out (the socket's 5 V) is where that supply comes in (R-34). Where the pin is
  out of order, the build ends the circuit's lines in a via each, straight out from their exits (R-36). A layout draws the via of a ground pad itself where a line could shut
  the pad in (USB-PD's, a capacitor's in a row), and where several pads share one: the unused pads of an analog
  switch are tied along their rows to one via under the chip.

## Rows
- **R-19** Each supply pin of the target has a via under the chip to its plane, and its smallest capacitor straight in
  front of it, lengthwise in the pin's own lane. The lines beside run straight past it. Where a neighbour's
  capacitor stands in the way, it stands behind that one. A pin whose net is led out to its row (R-23) has the
  capacitor in the lane of the ground pin beside it, joined to its way, or, without such a pin, at its supply's
  switch, beside the larger one (the STM32U585's VDDA). In front of a target with two rows of pads a
  capacitor takes three lanes: it stands between its pin and one beside that has no line, the ground pin if it can be,
  or behind the others. Under such a target the ways to the vias step aside at less than 45 degrees (0.7 mm per mm
  inwards), so that two of them keep their distance.
- **R-20** A circuit stands in front of its pin, turned straight out, as near to the pin as R-19 and R-23 leave it,
  and 1 mm from the pin's tip at the nearest. The switch of a supply (R-4) stands in the row like a circuit, with
  the rail's largest capacitor at its output, and so does the circuit of a pin out of order. VDD's switch, with the
  regulator of the 2.3 V, is a block of its own: once the lines are laid it stands in the room they leave, turned by
  a quarter turn at most, where its two lines to the tester are shortest and where its vias of VDD lie straight out
  from a side of VDD's island (R-35); its lines are joined like any net that is left (R-37). A capacitor that its
  pin's lane has no room for is a circuit too: the larger one of a pin that has two (VREF+, VDD11), and a
  line's (NRST). No capacitor is placed after the lines.
- **R-21** A row is worked out for its whole side at once: its circuits and plain lines in the order of the pins, none
  over the next, each as near to straight in front of its pin as the others allow. A circuit that works only close to
  its pins (a crystal, the regulator's coil) counts ten times. Where more stands in front of a side than it is long,
  the single series resistors stand in two ranks, the second 2.2 mm behind the first. The rows are worked out
  once, before the testers have their places (R-15), and so are the places of the lines out of order (R-36): each line
  heads for the middle of its tester's stretch.
- **R-22** A row lies within the length of its side (25.9 mm at the STM32U585, 23 mm at the MCXN947). At a corner, one of the two sides may go past it, and the
  other stays within; a corner that the one side does not use, the other may. The corners go to the sides that
  need them more: so that every row fits, and all rows together stand as near to their pins as they can (R-21's
  measure). The pin assignment, where it has the choice, keeps what
  stands in front of a side within the side's length: the pin a supply's switch stands at, and the pins whose roles
  bring a resistor.
- **R-23** The way from a pin to a circuit that stands aside runs straight out past the capacitors that lie on its
  way, then at 45 degrees, then along the side. The ways of a side keep the order of the pins. A circuit begins beyond
  the ways that pass under it. A circuit's own pin always runs to it; only a pin of a plane's net (VDD) reaches its
  circuit through the plane.
- **R-24** A plain line runs straight out only as far as what stands between it and the corner it turns to. It
  stays between the capacitors that stand beside its pin, with their tracks and vias, where the row leaves it the
  room.
- **R-25** The outermost circuit wider than 3 mm at each end of a side leans toward the corner there, if its lines turn
  that way: by half the angle of the way to its tester, and by no more than the side's spare width allows.

## Lines
- **R-26** A bus holds the lines of an uninterrupted run of pins on one side of a tester, whichever sides of the
  target they come from, in order or out of it. Each bus first leaves its tester: its lines close up, to 0.277 mm,
  or to what the grid asks of lines that go on slantwise (up to 0.31 mm), and run straight out only as far as
  something of the tester's own block stands between the bus and where its lines begin. Each line runs straight from its
  pad's tip to where the bus is closed up, so that the lines draw together like a fan; where something stands in
  that way, the line steps aside right in front of its pin, at 45 degrees. Closed up, the bus lies
  as near to the middle of its pins as the tester's capacitors and the buses beside it allow, at most 1.2 mm aside,
  and rather on the side its lines turn to: a shift to the other side counts three times as far. A
  bus between two of the tester's capacitors goes out past them, 3.1 mm; a bus with nothing beside it turns at its
  pins. Each line ends there on a point of the grid, and goes its own way from it (R-28). Every bus leaves its tester
  before the first line is laid.
- **R-27** The lines are laid one by one: tester by tester, the master first, and each tester's lines in the order of
  its pins, from the first pin after its longest run of pins without a line.
- **R-28** A line takes the shortest way from where it left its tester to its pin at the target, on the grid's points
  (R-12), through the room that R-29 and R-30 leave it. It is laid as far as where it first meets copper of its net
  that lies at the target already: its way out of the pin, or its circuit's line, also right at a part's pin. So
  lines that begin far apart run together only as far as their ways are the same.
- **R-29** A line keeps room for the lines still to come. Whatever stands beside its way has some of the lines after
  it still to pass between the two: the line next to it none, the line after that one, a thing as many as lie before
  it in the order of the pins. For each of them the line keeps one ring round the thing. How many lines lie before a
  thing follows from where it lies: round the tester for the tester's own parts, round the target for what stands in
  the rows; a line's own copper has the line's place. Straight on from both ends of every line, 0.1 mm are the
  line's own, so that no earlier line shuts it in.
- **R-30** A line passes in front of where the lines after it begin at the target, never between two of those
  beginnings: behind them lies the copper those lines end on. The lines of the testers not laid yet count as lines
  still to come, for this rule and for R-29: they begin at the target next to this tester's lines.

## Bus round the board
- **R-31** Every line between the master and the slaves (SYNC, TRIG, SWD, the clocks) runs in the bus round the board:
  on the bottom layer, outside the testers, in lanes 0.4 mm apart, the innermost 42.6 mm from the board's middle.
  At a side where a slave stands further out, the lanes lie up to 3 mm further out, but not at the master's side.
  The bus runs from the master both ways round the board, to each slave the shorter way, and is open on the far
  side. The way that leads to more slaves is the way the bus runs: the lines set out along it, and their columns
  (R-33) lie that way behind the master. So a line of the bus has one via at each chip.
- **R-32** Each slave has a bundle of five lanes of its own from the master: SWD data, SWD clock, clock, SYNC, TRIG,
  in the order in which the bus meets the slave's exits (R-16). Nothing branches at a slave. The lanes of a slave
  that lies the other way (slave 3, over the top edge) run back from the columns, past the master. They are the
  innermost five side by side that are free all the way and that leave inside them the first slave's five, since SYNC
  and TRIG reach only lanes inside theirs, and one for the SWD data of each other slave: those that pass between the
  legs of the USB socket (R-17). At a side where no other slave's lanes run they may lie up to four lanes nearer the
  middle than their count asks, if none are free otherwise.
  At the corners they pass they lie as the outermost lanes do, since no other lane runs there. The other slaves
  take the lanes that are left, the first slave's innermost. Past the last column, where the lanes that run back
  have ended, the lanes outside them step in at 45 degrees into their room: from there on the bus has no gap.
- **R-33** A line that begins on the bottom layer (SYNC and TRIG, from under the master) runs into its lane there. A
  line that begins on the top layer (SWD at the master's pins, a clock at the clock's block) stays on the top layer,
  over the lanes, as far as its column behind the master, and goes down there at a via on its lane. Each such line
  has a column of its own, 1 mm from the next. A net with several lanes (SYNC, TRIG, the SWD clock) is joined at
  its column by a bridge on the top layer, with a via onto each of its lanes. A line that begins outside its lane
  (a slave's clock, at the edge) runs straight on from where it begins, in a lane of its own on the top layer,
  to its column, and in over its bridge. The clock's block draws its resistors so that these lanes lie 0.5 mm
  apart, clear of the vias on the lanes beside them. A line to a lane that runs back comes on the top layer over
  that lane to its column, or outside if that way is not free. The columns follow each other so that no bridge
  crosses a line that is still on the top layer.
- **R-34** A supply that a block gives out and a circuit in a row takes (the socket's 5 V, for the switch of a signal
  pin, R-4) has no plane. It runs on the bottom layer from a via of the block to the via in the circuit's layout
  (R-18), in a lane of the ring under the target where its way is longer than a hop (R-36), and is laid after the
  lines out of order and the rails.

## What is left
- **R-35** Every pad of a plane's net (ground, 3.3 V, VDD) gets a via to its plane, at most 4 mm from the pad. No via
  that the router sets lies on a pad. VDD's island reaches out to a via that lies straight beside one of its sides
  (R-10); a pad beyond a corner of the island is joined to such a via by a hop.
- **R-36** A line out of order goes to its place in the bus on the bottom layer, comes up there at a via, and runs on
  from it on the top layer like a line in order (R-27 to R-30). It goes down at a via: a plain line at one under the
  chip, as a supply pin has (R-19), a line with a circuit at the one behind its circuit in the row (R-18, R-20). Its
  place lies between the two lines that its tester pin lies between, beyond the rows, and the lines beside it leave the
  via its room. It runs from there straight to its tester, or straight out past the row first. The crossings are laid before the lines, in the ring under the target: lanes round the target's
  middle, 0.4 mm apart, from the inner ends of its pads outwards, their corners cut. A line goes straight from its pin
  into its lane, follows the ring the shorter way round, turns straight out level with its place, and comes up there.
  It runs along the board's sides and at 45 degrees only. The lanes have the order in which the fewest lines cross.
  One that has to pass another goes round its end, or changes to the top layer under the target, where no line runs;
  where something lies in its lane it steps aside and comes back as soon as it can. A rail with pins on several sides
  of the target takes the next free lane for each way that is longer than a hop; a shorter one is searched from either
  end, and the shorter way is kept.
- **R-37** Any other net that the top layer leaves open is joined there, with hops under what it has to cross (R-11)
  and as few changes of layer as it can. A net that needs a longer hop is a fault. What is left changes layers at a
  via its net has already, such as the via under the chip, before it gets a new one. A hop's pieces run along the
  board's sides and at 45 degrees. A net that finds no way was shut in by one before it: all are laid again with that
  one first, in every order that this leads to; where a line begins, 1 mm straight on is kept for it.
- **R-38** Last, the sharp corners are cut (R-13), and a layout's lead is cut back to where its line joins it, on both
  layers; a via that nothing of its net reaches any more goes. Then
  the side steps go out of the tracks: where two pieces of a way, drawn on, meet at a bend of 45 degrees at most,
  the two take the place of what lies between them, if the way gets no longer, keeps clear of all other copper, and
  passes between no part's pads (R-12). Two pieces that run alike side by side are joined by one straight piece
  from the first one's end to 0.2 mm before the last one's, if it bends by 15 degrees at most there, else by one
  piece at 45 degrees. So a line's pieces may lie off the grid's 45 degrees where that is the straighter way. The
  corners are cut once more after each of these steps, since a lead that is cut back and pieces that became one
  leave the room for a cut. What stays sharp: a corner where a third track joins (a layout's), one with a leg too short
  to cut, and one with no room beside it.

## Faults and checks
- **R-39** The run is one pass. The first thing that does not fit stops it and is named. Apart from the order of
  what is left (R-37) and of the crossings, the router tries no other arrangement: a fault means that a rule or an input is wrong, and it goes to the human.
- **R-40** After the run, KiCad's check finds no error and no copper that joins nothing, and no line is longer than
  its layout hint allows.

## Why everything is routable
A board is complete when no line has to cross another, and every line has room. The pin assignment gives the first.
The board has the room for the second; the rules have to give it out so that nothing is left without.

| What it rests on | Who sees to it | Holds |
|---|---|---|
| No line has to cross another. The lines leave the target in the order of its pins, and reach each tester in the same order (R-5 to R-7). A circuit keeps the order (R-18), a capacitor stays in its pin's lane (R-19), and what runs between the testers stays outside them (R-31). | the pin assignment and the layouts; the router checks the order of each bus | yes; the pins out of order cross below to their place in that order (R-36) |
| Each row has room along its side (R-22). | the router: the corners go to the sides that need them | yes |
| Each circuit has room in depth, between the capacitors and a tester (R-15, R-20). | the router: the tester makes way | yes |
| The lines that pass between a row and a tester have room (R-15). | the router: the tester makes way, by the rings the lines between need (R-29) | yes |
| Each bus has a way out of its tester (R-26). | the router: the lines of a run close up as one, and lie aside of the tester's capacitors | yes on this pin assignment; no rule proves it for every run |
| Each line has a way from its tester to its pin (R-27 to R-30). | the router: each line keeps the rings for the lines after it, and stays in front of their beginnings | yes on both boards |
| What is left finds its way to a plane or over a hop (R-35 to R-37). | the search on both layers, net after net, with no room kept for the next | yes on this pin assignment; no rule proves it for every one |
| Each line between the testers has a lane (R-31 to R-33). | the router: the lanes nest, a slave's exits meet them in their order, and no bridge crosses a line | yes |

## Where the code differs
Measured on 2026-12-31 on the pin assignments in the boards' `build/pins.json`: every net of both boards is joined, and
KiCad finds nothing. The STM32U585's board has 268 vias and 2.01 m of track on the bottom layer, the MCXN947's 314 and
2.05 m, the bus included. The placement and the routing take 33 s and 49 s of processor time.

- **D-1 How many lines lie before a thing (R-29).** The code takes it from where the thing lies: the place of its
  points round the tester, against the ends of the tester's lines, or round the target, against the lines'
  beginnings. It does not follow the copper. Where a way out of a pin climbs at 45 degrees, a thing beside it may
  get a count that is one or two off; such things lie close to the pins, where no line of a tester passes.
- **D-2 Line length (R-40).** The check compares a line's straight way, times 1.5, with its hint. It does not measure
  the track that is laid.
- **D-3 A track between the pads of a part (R-12).** The wall holds the lines and what is left. The bus round the
  board and the layouts are not held to it. No track of the bus or of a layout lies so.
- **D-4 The widths the pin assignment counts (R-22).** It does not count the capacitors that stand in a row as
  circuits (on the STM32U585's board NRST's, VREF+'s, and VDD11's).
- **D-5 Guideline S-5.** It says that existing tools place and route. The router is the board's own code; KiCad
  checks the result.

## Open
One decision each, the human's.
1. **The right side's row of the STM32U585's board (R-22).** In the assignment of 2026-12-24 it needed 31.3 mm for a
   side of 25.9 mm, and its circuits stood up to 10.5 mm aside of their pins. The pin assignment can't help further:
   4.6 mm over is its proven least, since slave 3 holds the right side's upper pins and the whole top side with all
   its 46 pins. Of the 31.3 mm, 5.4 mm are the 0.3 mm kept free on both sides of each of its nine circuits; with 0.1
   mm there the row needs 27.7 mm (tried, outside the code: all lines are laid).
2. **Guideline S-5 (D-5).** Its wording.
