# Where the CAD kernel falls short

Each entry says what is missing or wrong in SolidCraft v0.77.0, how RocketWright
gets by, and what an issue upstream would say. None of them is filed. Look at
each again when the pin moves.

## A long modelled thread takes too long

`Thread` with `modeled` cuts one groove through the whole length. M6 on a 10 core
machine with five times the work it has cores for: 10 turns 5 to 6 s, 20 turns 9
to 14 s, 30 turns 23 to 29 s, 40 turns 41 s. Upstream's own tests give a quarter
of an hour for M8 x 60. A rebuild has 30 s.

*Here:* a thread of more than 30 turns is refused before the kernel is asked, and
says to thread a shorter length, or to make it cosmetic, which cuts nothing and
keeps the size, pitch and length with the part.

*Upstream:* cut the groove of one turn and repeat it along the thread.

## A coil that runs into itself is made

`Coil` winds a section that is taller than its pitch, or that its axis goes
through, into a solid whose turns cover each other. It passes the kernel's own
check, and its volume is the one asked for.

*Here:* the adapter looks at the outline first: it must stay on one side of the
axis, and must not cross itself moved by one pitch.

*Upstream:* refuse a section that meets itself moved by the pitch.

## Thickening leaves the surface behind

`Thicken` needs a surface body, which stays in the part beside the wall made from
it.

*Here:* the surface is made just before and removed just after, and none of it is
in the part the document describes.

## Threads with a taper or several starts

They build, but no closed form checks them here, and nothing in a rocket has
asked for one.

*Here:* refused as unsupported.
