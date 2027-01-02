# Build brief: a lit model rocket for a night launch

Build the parts that light a clear section of a model rocket from the inside, plus the sled that
carries the battery and electronics in the bay below it. All dimensions are millimetres. The
parts must be solid, exact CAD parts with round holes and round tubes, driven by named
parameters, and they must export as STEP (exact surfaces) and as STL and 3MF for printing.

## What goes where

The rocket has a clear payload section that sits in the airframe stack above the motor section.

- **Clear tube**: polycarbonate, 66 outer diameter, 63 inner diameter, 300 long.
- **Light carrier**: a printed tube centred inside the clear tube, 38 outer diameter, 35 inner
  diameter, 280 long. It carries four LED strips, one every 90 degrees.
- **LED strips**: four, each with 16 addressable LEDs at 16.6 pitch, 64 LEDs in all.
- **Electronics sled**: printed, slides into the 63 bore of the bay below on two threaded rods.
  It is a separate part and is not in the light assembly.

## Parts

Each part has its own X, Y, Z. X always runs along the rocket.

Ids and files. In the rocket the parts are named `sled`, `led`, `light_strip` and `carrier` (an id
cannot hold a hyphen), and each is exported as `out/<id>.step`, `out/<id>.stl` and `out/<id>.3mf`.
The gold files keep the older name `light-strip`.

### 1. One LED light (`led`)

One LED on its own 16.6 long piece of strip, joined as a single solid.

- Strip piece: 16.6 long, 10 wide, 0.3 thick.
- LED package: 5.0 x 5.0 x 1.6 tall, in the middle of the strip piece, standing on its top face.
- Light window: a round recess in the top of the package, 4 diameter, 0.6 deep, centred, flat floor.
  The floor of the recess is the face that emits light; no other face does.

### 2. Light strip (`light-strip`)

The LED light repeated 16 times along X at 16.6 pitch and joined into one solid, 265.6 long. The
pieces meet end to end, so the strip is continuous.

### 3. Light carrier (`carrier`)

- Tube: 38 outer diameter, 35 inner diameter, 280 long.
- Four flats, each 10.4 wide, cut along the full length of the outside, 90 degrees apart. The width
  sets the depth: each flat lies sqrt(19^2 - 5.2^2) = 18.2746 from the axis, 0.7254 below the
  original round surface. A strip lies on each flat with 0.2 to spare on each side.
- Four wire holes, 6 diameter, one through the middle of each flat into the bore, centred 15 from
  one end. All four are at the same end.

### 4. Electronics sled (`sled`)

- Plate: 150 long, 58 wide, 3 thick. Its four vertical corner edges are rounded to 1 radius.
- Two rails under the plate, full length, 11 outer diameter, 40 apart centre to centre, with 6.6
  bores right through for 1/4 inch threaded rod. The rail centres are 4.5 below the underside of the
  plate, so each rail sinks 1 into the plate and is joined to it.
- Four standoffs on top, 6 diameter, 5 tall, with their centres on a 58 x 23 rectangle. Each has a
  2.2 pilot hole that goes through the standoff and the plate.
- Battery cradle on top: two walls 70 long, 2 thick, 20 tall, with 36 clear between them. They stop
  2 short of the far end. Both long top edges of each wall are rounded to 1 radius, which makes the
  top of the 2 thick wall a full half round.
- Two strap slots through the plate, 12 long (along X) and 3 wide, side by side between the walls,
  halfway along them, centred 12 either side of the middle.
- One switch hole through the plate, 6.2 diameter, on the centre line, 6 from the near end.
- Fit: with the top of the plate on the bore's centre line, everything must stay inside a 63 bore.
  The plate's lower corners come closest, 2.35 from the wall.

### 5. Light assembly (`light-assembly`)

Six bodies: the clear tube, the carrier and four strips, all on one axis.

- The carrier is centred end to end in the clear tube, 10 in from each end.
- Each strip lies on its flat, touching it, LEDs facing outward, centred end to end.
- No two bodies may overlap. The LED tops lie 20.1746 from the axis, which leaves 11.3254 to the clear
  tube above the middle of an LED and 11.17 at its corners.

## Exact positions

**Sled.** X = 0 is the near end (switch end), X = 150 the far end (battery end). Y = 0 is the
middle. Z = 0 is the top of the plate, which is also the centre line of the bore.

| Feature | X | Y | Z |
|---|---|---|---|
| Plate | 0 to 150 | -29 to 29 | -3 to 0 |
| Corner rounding, radius 1 | the four corners | | full plate thickness |
| Rails and rod bores, axis along X | 0 to 150 | centres -20 and 20 | centre -7.5 |
| Standoffs and pilot holes, axis along Z | centres 16 and 74 | centres -11.5 and 11.5 | standoff 0 to 5, hole -3 to 5 |
| Battery walls | 78 to 148 | -20 to -18 and 18 to 20 | 0 to 20 |
| Strap slots | 107 to 119 (centre 113) | -13.5 to -10.5 and 10.5 to 13.5 | through the plate |
| Switch hole, axis along Z | centre 6 | centre 0 | through the plate |

**LED light.** X = 0 is the start of the strip piece, Y = 0 the middle, Z = 0 the underside.

| Feature | X | Y | Z |
|---|---|---|---|
| Strip piece | 0 to 16.6 | -5 to 5 | 0 to 0.3 |
| LED package | 5.8 to 10.8 | -2.5 to 2.5 | 0.3 to 1.9 |
| Light window, axis along Z | centre 8.3 | centre 0 | 1.3 to 1.9 |

**Light strip.** The first LED light is the one above; copies step by +16.6 in X. LED centres are at
X = 8.3 + 16.6 k for k = 0 to 15, so 8.3 to 257.3. The strip runs from X = 0 to 265.6.

**Carrier.** The tube's axis is the X axis. X = 0 is the wire-hole end.

| Feature | X | Around the axis |
|---|---|---|
| Tube | 0 to 280 | centred on Y = 0, Z = 0 |
| Flats, 18.2746 from the axis | 0 to 280 | facing +Z, -Y, -Z, +Y |
| Wire holes, one square to each flat | centre 15 | +Z, -Y, -Z, +Y, on the middle of the flat |

**Light assembly.** The common axis is the X axis. X = 0 is the wire-hole end.

| Body | X | Placed by |
|---|---|---|
| Clear tube | 0 to 300 | not moved |
| Carrier | 10 to 290 | moved +10 in X; wire holes are now at X = 25 |
| Strip 1 | 17.2 to 282.8 | moved +17.2 in X and +18.2746 in Z, LEDs facing +Z |
| Strips 2, 3, 4 | 17.2 to 282.8 | strip 1 turned 90, 180 and 270 degrees about X, facing -Y, -Z, +Y |

LED centres in the assembly run from X = 25.5 to X = 274.5.

## Materials and look

| Part | Material | Look | Density to use |
|---|---|---|---|
| Clear tube | polycarbonate | clear | 1200 kg/m^3 |
| Carrier, sled | printed PETG | opaque | 1270 kg/m^3 |
| LED packages | | white, with an emitting top face (the light window) | in the strip figure |
| Strips | | white | 0.03 kg per metre, LEDs included |

Expected mass of the gold parts. Printed parts count as solid plastic; a print with sparse infill is lighter.

| Part | Gold volume, mm^3 | Expected mass |
|---|---|---|
| Electronics sled | 48731.119 | 61.89 g |
| Light carrier | 42410.663 | 53.86 g |
| Clear tube | 91184.727 | 109.42 g |
| One LED light | 82.260 | 0.50 g (0.0166 m of strip) |
| One light strip | 1316.163 | 7.97 g (0.2656 m of strip) |
| Light assembly | 138860.041 | 195.15 g (tube, carrier and four strips) |

## Changes that must work

Each change is one parameter edit. The model must rebuild with no errors. A script makes each change with no agent
involved, so the names are fixed: the sled's length is the parameter `sled_length`, the strip's LED
count is the parameter `led_count`, and the clear tube is the rocket's own payload tube, from whose
length the carrier and the strips take their positions: they stay centred in it and keep their own
lengths (carrier 280, strips 265.6).

| Change | What must hold | Volume, mm^3 | Overall size |
|---|---|---|---|
| Sled length 150 to 170 | Rails and bores run the full 170. Battery walls and strap slots move with the far end (walls X 98 to 168, slot centres X 133). Standoffs and switch hole stay put. All roundings survive. | 54471.987 | 170 x 58 x 33 |
| LEDs per strip 16 to 12 | One solid, 12 round windows, same pitch. | 987.122 | 199.2 x 10 x 1.9 |
| Clear tube length 300 to 320 | Carrier and strips stay centred (carrier X 20 to 300, strips X 27.2 to 292.8), still seated, no overlaps. | 144939.023 (whole assembly) | 320 x 66 x 66 |

## Notes on the gold build

The gold parts were built with the SolidCraft 0.77.0 command-line tool. Where the first intent and the
gold parts differ, this brief follows the gold parts:

- **Board size.** The intent said standoffs "for a 58 x 23 mm board". The gold puts the standoff
  centres 58 x 23 apart, so the board that fits is larger than 58 x 23, or 58 x 23 is its hole pattern.
- **Pilot holes** go right through the plate, 8 deep in all. The intent did not give a depth.
- **Wall tops.** 1 mm rounding on both edges of a 2 mm wall leaves no flat: the top is a half round.
- **LED light.** The gold part is the LED on its 16.6 piece of strip, not the bare package, and each
  strip is one fused solid. A program that needs separate white strip and glowing window must colour
  faces, not bodies.
- **Carrier size.** The four flats cut the points that would measure 38, so the gold's overall size is
  280 x 36.549 x 36.549. The round parts between the flats are still 38 in diameter.
- **Wire holes are covered.** In the assembly each hole spans X = 22 to 28 and the strip starts at 17.2,
  so the first LED (X = 25.5) sits over the hole. Wires have to leave through the strip's underside.
- **LED count in the assembly.** The gold changed 16 to 12 on the strip alone. Its assembly centres
  the strips with a typed length of 265.6, so a 12-LED strip there would not re-centre itself. A better
  build links the two.
- **Look.** The gold models carry plain colours only: strips #E8E4D8, carrier #5B6670, clear tube #BFE3F2
  at 25 % opacity, and a grey-blue sled. Nothing in them glows.
- **Not in the gold:** the rest of the airframe, the motor section, rods, battery, board, wiring, end
  rings that would hold the carrier centred, and which end of the light assembly faces the motor.
