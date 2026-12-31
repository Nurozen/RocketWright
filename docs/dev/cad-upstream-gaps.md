# Where the CAD kernel falls short

Each entry says what is missing or wrong in SolidCraft v0.77.0, how RocketWright
gets by, and what an issue upstream would say. None of them is filed. Look at
each again when the pin moves.

## Thickening leaves the surface behind

`Thicken` needs a surface body, which stays in the part beside the wall made from
it.

*Here:* the surface is made just before and removed just after, and none of it is
in the part the document describes.
