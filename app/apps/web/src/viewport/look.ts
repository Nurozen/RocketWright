/** The two looks of the rocket's view, for what must not load the renderer (`night.ts` draws the second). */
export type Look = "studio" | "night";

/** `userData` of a detail that is left out at Night: under it is the part as it is made. */
export const STUDIO_ONLY = "rwStudioOnly";

/** The brightness Night opens at; 1 draws a part's light as strong as its look says. */
export const NIGHT_BRIGHTNESS = 0.7;

/** Night's backdrop, top to bottom (sRGB): the view's own colour under the canvas, and drawn in it. */
export const NIGHT_BACKDROP = ["#0c0f11", "#07090a"] as const;
