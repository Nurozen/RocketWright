/**
 * Reads the outlines of an SVG picture: paths and the basic shapes, moved and
 * sized as the groups they are in say. Its y goes down; a sketch's goes up. A
 * length is in mm by the picture's own size, or 1/96 inch where it has none
 * (SVG 2, W3C).
 */
import type { P2 } from "../model.ts";
import type { Cubic } from "../spline.ts";
import { after, on, Pen, STAY, type Affine, type FileDrawing } from "./curves.ts";

const PX = 25.4 / 96;
const MM: Readonly<Record<string, number>> = { "": PX, px: PX, mm: 1, cm: 10, q: 0.25, in: 25.4, pt: 25.4 / 72, pc: 25.4 / 6 };
/** What holds drawings that are only used elsewhere. */
const ASIDE = new Set(["defs", "symbol", "clippath", "mask", "marker", "pattern", "lineargradient", "radialgradient", "filter", "style", "title", "desc", "metadata", "script", "namedview"]);
const CALLED: Readonly<Record<string, string>> = { text: "text", image: "picture", use: "copy of a symbol", foreignobject: "piece of another document" };

const NUMBER = /[-+]?(?:\d+\.?\d*|\.\d+)(?:e[-+]?\d+)?/gi;
const numbers = (s: string | null): number[] => (s?.match(NUMBER) ?? []).map(Number);
/**
 * What a file declares, `<!ENTITY name "text">`: some programs write their
 * addresses and styles so. A browser takes no file with a name in it that
 * nobody declared, and follows one that stands for more text than there is room
 * for, so they are put in here: those that are plain text, and a mark for any
 * other, which matters only where something is read.
 */
const ENTITY = 4096;
const ENTITIES = 1000;
const FILLED = 1 << 24;
const [OPEN, SHUT] = ["\ue000", "\ue001"];
const OWN = new Set(["amp", "lt", "gt", "quot", "apos"]);
const READ = ["d", "points", "transform", "viewBox", "display", "x", "y", "width", "height", "r", "rx", "ry", "cx", "cy", "x1", "y1", "x2", "y2"];
const DOCTYPE = /<!DOCTYPE[^[>]*(?:\[([\s\S]*?)\]\s*)?>/;

function filled(text: string): string {
  const type = DOCTYPE.exec(text);
  const known = new Map<string, string>();
  for (const [, name, , value] of (type?.[1] ?? "").matchAll(/<!ENTITY\s+([^\s%"']+)\s+(["'])([\s\S]*?)\2/g)) {
    if (known.size < ENTITIES && !known.has(name!) && value!.length <= ENTITY && !/[&<]/.test(value!)) known.set(name!, value!.replaceAll('"', "&quot;").replaceAll("'", "&apos;"));
  }
  let long = 0;
  return (type === null ? text : text.slice(0, type.index) + text.slice(type.index + type[0].length)).replace(/&([^\s;&<#"']+);/g, (all, name: string) => {
    if (OWN.has(name)) return all;
    const put = known.get(name) ?? `${OPEN}${name.slice(0, 40)}${SHUT}`;
    long += put.length;
    if (long > FILLED) throw new Error("This SVG picture is too long with its entities put in.");
    return put;
  });
}
/** Something that is read says what nobody declared. */
function known(root: Element): void {
  for (const e of [root, ...root.querySelectorAll("*")])
    for (const key of READ) {
      const lost = new RegExp(`${OPEN}(.*?)${SHUT}`).exec(e.getAttribute(key) ?? "")?.[1];
      if (lost !== undefined) throw new Error(`The SVG picture is damaged: &${lost}; in its "${key}" is not text that it declares.`);
    }
}

/** In mm; null for a share of the page, or nothing. */
function length(s: string | null): number | null {
  const m = /^\s*([-+\d.e]+)\s*([a-z]*)\s*$/i.exec(s ?? "");
  const k = m === null ? undefined : MM[m[2]!.toLowerCase()];
  return k === undefined || !Number.isFinite(Number(m![1])) ? null : Number(m![1]) * k;
}

export function readSvg(text: string): FileDrawing {
  const whole = filled(text);
  const doc = new DOMParser().parseFromString(whole, "image/svg+xml");
  const root = doc.documentElement;
  if (root.localName.toLowerCase() !== "svg" || doc.getElementsByTagName("parsererror").length > 0) throw new Error("This is not an SVG picture, or it is damaged.");
  if (whole.includes(OPEN)) known(root);
  const [x = 0, y = 0, w = 0, h = 0] = numbers(root.getAttribute("viewBox"));
  const [wide, high] = [length(root.getAttribute("width")), length(root.getAttribute("height"))];
  const ks = [wide !== null && w > 0 ? wide / w : null, high !== null && h > 0 ? high / h : null].filter((k) => k !== null && k > 0) as number[];
  const k = ks.length === 0 ? PX : Math.min(...ks);
  const pen = new Pen();
  walk(pen, root, [k, 0, 0, -k, -k * x, k * y]);
  pen.look(true);
  return { curves: pen.curves, unit: 1, off: pen.off, left: pen.left() };
}

function walk(pen: Pen, el: Element, by: Affine): void {
  for (const e of el.children) {
    pen.look();
    const name = e.localName.toLowerCase();
    if (ASIDE.has(name) || e.getAttribute("display") === "none" || /display\s*:\s*none/.test(e.getAttribute("style") ?? "")) continue;
    const m = after(by, transform(e.getAttribute("transform")));
    const n = (key: string): number => {
      const v = length(e.getAttribute(key));
      return v === null ? 0 : v / PX;
    };
    switch (name) {
      case "g":
      case "a":
      case "switch":
        walk(pen, e, m);
        break;
      case "svg":
        walk(pen, e, after(m, [1, 0, 0, 1, n("x"), n("y")]));
        break;
      case "path":
        path(pen, m, e.getAttribute("d") ?? "");
        break;
      case "line":
        pen.line(on(m, [n("x1"), n("y1")]), on(m, [n("x2"), n("y2")]));
        break;
      case "circle":
        pen.round(m, [n("cx"), n("cy")], [n("r"), 0], [0, n("r")]);
        break;
      case "ellipse":
        pen.round(m, [n("cx"), n("cy")], [n("rx"), 0], [0, n("ry")]);
        break;
      case "polyline":
      case "polygon": {
        const v = numbers(e.getAttribute("points"));
        pen.run(Array.from({ length: v.length >> 1 }, (_, i) => on(m, [v[2 * i]!, v[2 * i + 1]!])), name === "polygon");
        break;
      }
      case "rect": {
        const [x, y, w, h] = [n("x"), n("y"), n("width"), n("height")];
        const [a, b] = [e.hasAttribute("rx") ? n("rx") : n("ry"), e.hasAttribute("ry") ? n("ry") : n("rx")];
        const [rx, ry] = [Math.min(a, w / 2), Math.min(b, h / 2)];
        if (w <= 0 || h <= 0) break;
        const p = (px: number, py: number): P2 => on(m, [px, py]);
        pen.line(p(x + rx, y), p(x + w - rx, y));
        pen.line(p(x + w, y + ry), p(x + w, y + h - ry));
        pen.line(p(x + w - rx, y + h), p(x + rx, y + h));
        pen.line(p(x, y + h - ry), p(x, y + ry));
        if (rx > 0 && ry > 0) [[x + w - rx, y + ry, -90], [x + w - rx, y + h - ry, 0], [x + rx, y + h - ry, 90], [x + rx, y + ry, 180]].forEach(([cx, cy, from]) => pen.round(m, [cx!, cy!], [rx, 0], [0, ry], (from! * Math.PI) / 180, Math.PI / 2));
        break;
      }
      default:
        if (CALLED[name] !== undefined) pen.leave(CALLED[name]);
    }
  }
}

function transform(s: string | null): Affine {
  let m = STAY;
  for (const [, name, args] of (s ?? "").matchAll(/(\w+)\s*\(([^)]*)\)/g)) {
    const v = numbers(args!);
    const [a = 0, b = 0, c = 0] = v;
    const t = (a * Math.PI) / 180;
    const turn: Affine = [Math.cos(t), Math.sin(t), -Math.sin(t), Math.cos(t), 0, 0];
    const step: Affine | null =
      name === "matrix" && v.length === 6
        ? (v as unknown as Affine)
        : name === "translate"
          ? [1, 0, 0, 1, a, b]
          : name === "scale"
            ? [a, 0, 0, v.length > 1 ? b : a, 0, 0]
            : name === "rotate"
              ? after(after([1, 0, 0, 1, b, c], turn), [1, 0, 0, 1, -b, -c])
              : name === "skewX"
                ? [1, 0, Math.tan(t), 1, 0, 0]
                : name === "skewY"
                  ? [1, Math.tan(t), 0, 1, 0, 0]
                  : null;
    if (step !== null) m = after(m, step);
  }
  return m;
}

const TAKES: Readonly<Record<string, number>> = { m: 2, l: 2, h: 1, v: 1, c: 6, s: 4, q: 4, t: 2, a: 7, z: 0 };

function path(pen: Pen, m: Affine, d: string): void {
  let [at, start]: [P2, P2] = [[0, 0], [0, 0]];
  /** The handle the next smooth curve mirrors, and of which kind. */
  let handle: { of: "c" | "q"; at: P2 } | null = null;
  let curves: Cubic[] = [];
  const flush = (): void => {
    if (curves.length > 0) pen.beziers(curves.map((c) => c.map((p) => on(m, p)) as unknown as Cubic));
    curves = [];
  };
  const straight = (to: P2): void => {
    flush();
    pen.line(on(m, at), on(m, to));
    at = to;
  };
  for (const [, letter, rest] of d.matchAll(/([mlhvcsqtaz])([^mlhvcsqtaz]*)/gi)) {
    let key = letter!.toLowerCase();
    const near = letter === key;
    const v = key === "a" ? arcNumbers(rest!) : numbers(rest!);
    const takes = TAKES[key]!;
    if (key === "z") {
      straight(start);
      handle = null;
      continue;
    }
    for (let i = 0; i + takes <= v.length; i += takes) {
      const from = at;
      const p = (k: number): P2 => (near ? [from[0] + v[i + k]!, from[1] + v[i + k + 1]!] : [v[i + k]!, v[i + k + 1]!]);
      const mirrored = (of: "c" | "q"): P2 => (handle?.of === of ? [2 * from[0] - handle.at[0], 2 * from[1] - handle.at[1]] : from);
      const cubic = (a: P2, b: P2, to: P2): void => {
        curves.push([from, a, b, to]);
        handle = { of: "c", at: b };
        at = to;
      };
      const quad = (q: P2, to: P2): void => {
        const third = (e: P2): P2 => [e[0] + (2 / 3) * (q[0] - e[0]), e[1] + (2 / 3) * (q[1] - e[1])];
        curves.push([from, third(from), third(to), to]);
        handle = { of: "q", at: q };
        at = to;
      };
      if (key === "c") cubic(p(0), p(2), p(4));
      else if (key === "s") cubic(mirrored("c"), p(0), p(2));
      else if (key === "q") quad(p(0), p(2));
      else if (key === "t") quad(mirrored("q"), p(0));
      else {
        handle = null;
        if (key === "m") {
          flush();
          at = start = p(0);
          // More places after the first are lines.
          key = "l";
        } else if (key === "l") straight(p(0));
        else if (key === "h") straight([v[i]! + (near ? from[0] : 0), from[1]]);
        else if (key === "v") straight([from[0], v[i]! + (near ? from[1] : 0)]);
        else {
          flush();
          const to = p(5);
          arc(pen, m, from, to, v.slice(i, i + 5));
          at = to;
        }
      }
    }
  }
  flush();
}

/** The two flags of an arc can stand without anything between them. */
function arcNumbers(s: string): number[] {
  const out: number[] = [];
  let rest = s;
  while (out.length < 7 * 10_000) {
    const flag = out.length % 7 === 3 || out.length % 7 === 4;
    const m = (flag ? /^[\s,]*([01])/ : /^[\s,]*([-+]?(?:\d+\.?\d*|\.\d+)(?:e[-+]?\d+)?)/i).exec(rest);
    if (m === null) break;
    out.push(Number(m[1]));
    rest = rest.slice(m[0].length);
  }
  return out;
}

/** From its two ends to its centre: SVG 2, appendix B.2.4. */
function arc(pen: Pen, m: Affine, a: P2, b: P2, [rx0 = 0, ry0 = 0, deg = 0, large = 0, left = 0]: readonly number[]): void {
  let [rx, ry] = [Math.abs(rx0), Math.abs(ry0)];
  if (rx < 1e-12 || ry < 1e-12) return pen.line(on(m, a), on(m, b));
  const t = (deg * Math.PI) / 180;
  const [cos, sin] = [Math.cos(t), Math.sin(t)];
  const [dx, dy] = [(a[0] - b[0]) / 2, (a[1] - b[1]) / 2];
  const [x, y] = [cos * dx + sin * dy, -sin * dx + cos * dy];
  if (Math.hypot(x, y) < 1e-12) return;
  const grow = Math.sqrt(Math.max(1, (x / rx) ** 2 + (y / ry) ** 2));
  [rx, ry] = [rx * grow, ry * grow];
  const over = (x * ry) ** 2 + (y * rx) ** 2;
  const k = (large === left ? -1 : 1) * Math.sqrt(Math.max(0, ((rx * ry) ** 2 - over) / over));
  const [cx, cy] = [(k * rx * y) / ry, (-k * ry * x) / rx];
  const c: P2 = [cos * cx - sin * cy + (a[0] + b[0]) / 2, sin * cx + cos * cy + (a[1] + b[1]) / 2];
  const from = Math.atan2((y - cy) / ry, (x - cx) / rx);
  let by = Math.atan2((-y - cy) / ry, (-x - cx) / rx) - from;
  if (left === 1 && by < 0) by += 2 * Math.PI;
  if (left === 0 && by > 0) by -= 2 * Math.PI;
  pen.round(m, c, [rx * cos, rx * sin], [-ry * sin, ry * cos], from, by);
}
