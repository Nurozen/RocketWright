import { describe, expect, it } from "vitest";
import { sizeText } from "./values.ts";

describe("a size as it is typed", () => {
  it("is kept to the last digit, in the project's unit where it has none of its own", () => {
    const said = (typed: string, kind: "length" | "angle", units: "in" | "mm" | "cm" | "m") => sizeText(typed, kind, units, []);
    expect(said("0.0625", "length", "in")).toEqual({ value: "0.0625 in" });
    expect(said("1.1875", "length", "in")).toEqual({ value: "1.1875 in" });
    expect(said("0.0004", "length", "in")).toEqual({ value: "0.0004 in" });
    expect(said("12", "length", "mm")).toEqual({ value: "12 mm" });
    expect(said(" +12.00005 ", "length", "mm")).toEqual({ value: "12.00005 mm" });
    expect(said("1.25", "length", "cm")).toEqual({ value: "1.25 cm" });
    expect(said("22.125", "angle", "in")).toEqual({ value: "22.125 deg" });
    expect(said("0.0625 in", "length", "mm")).toEqual({ value: "0.0625 in" });
    expect(said("0", "angle", "mm")).toEqual({ value: "0 deg" });
  });
  it("is refused where it is nothing, or less", () => {
    for (const typed of ["0", "0.0", "-3", ""]) expect(sizeText(typed, "length", "in", []), typed).toHaveProperty("why");
  });
});
