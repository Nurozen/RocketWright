/**
 * The session's millimetres as the project shows lengths. It answers in mm,
 * mm² and mm³ whatever the project's units are; only the scale changes here.
 */
import { trimNum } from "../../ui/fields/units.ts";
import type { Units } from "../../state/types.ts";

/** Per millimetre, and the decimals that keep a hundredth of one. */
const LENGTH: Record<Units, { per: number; digits: number }> = {
  mm: { per: 1, digits: 2 },
  cm: { per: 0.1, digits: 3 },
  m: { per: 1e-3, digits: 5 },
  in: { per: 1 / 25.4, digits: 4 },
};

/** "42,400": every number the page says, whatever it is of, has its thousands apart. */
const grouped = (s: string): string => s.replace(/^(-?)(\d{4,})/, (_, sign: string, whole: string) => sign + whole.replace(/\B(?=(\d{3})+$)/g, ","));

const number = (x: number, digits: number): string => {
  const s = trimNum(x.toFixed(digits));
  return s === "-0" ? "0" : grouped(s);
};

/** At least three figures that say something, however small it is. */
function figures(x: number, digits: number): number {
  const lead = x === 0 ? 0 : -Math.floor(Math.log10(Math.abs(x))) + 2;
  return Math.min(9, Math.max(digits, lead));
}

export function lengthText(mm: number, units: Units): string {
  const u = LENGTH[units];
  return `${number(mm * u.per, u.digits)} ${units}`;
}

/** "10, -4, 25.5 mm" */
export function pointText(mm: readonly number[], units: Units): string {
  const u = LENGTH[units];
  return `${mm.map((v) => number(v * u.per, u.digits)).join(", ")} ${units}`;
}

export function areaText(mm2: number, units: Units): string {
  const x = mm2 * LENGTH[units].per ** 2;
  return `${number(x, figures(x, 1))} ${units}²`;
}

export function volumeText(mm3: number, units: Units): string {
  const x = mm3 * LENGTH[units].per ** 3;
  return `${number(x, figures(x, 1))} ${units}³`;
}

export function angleText(deg: number): string {
  return `${number(deg, 2)}°`;
}

/** Per kilogram. */
const MASS: Record<string, number> = { g: 1e3, kg: 1, oz: 16 / 0.45359237, lb: 1 / 0.45359237 };

/** `declared` is the project's own mass unit, when it names one. */
export function massText(kg: number, units: Units, declared?: string): string {
  const unit = declared !== undefined && MASS[declared] !== undefined ? declared : units === "in" ? "oz" : "g";
  const x = kg * MASS[unit]!;
  return `${number(x, figures(x, 1))} ${unit}`;
}

const N = String.raw`-?\d+(?:\.\d+)?`;
const POINT = String.raw`\(${N}(?:, ${N})*\)`;
/** A point or two with one unit after them, or a number with a unit of length, area or volume. */
const SIZED = new RegExp(String.raw`(${POINT}(?: to ${POINT})?) mm\b|(${N}) mm(?:\^?([23])|([²³])|\b)`, "g");

/** Sizes inside a sentence of the session's ("diameter 11 mm", "volume 30300 mm³", "box (0, 0, 0) to (40, 20, 3) mm") in the project's unit. */
export function inUnits(text: string, units: Units): string {
  if (units === "mm") return text;
  return text.replace(SIZED, (_, points: string | undefined, n: string, power: string | undefined, raised: string | undefined) => {
    if (points !== undefined) return `${points.replace(/\(([^)]*)\)/g, (_all, list: string) => `(${pointText(list.split(", ").map(Number), units).replace(` ${units}`, "")})`)} ${units}`;
    const size = power === "3" || raised === "³" ? volumeText : power === "2" || raised === "²" ? areaText : lengthText;
    return size(Number(n), units);
  });
}
