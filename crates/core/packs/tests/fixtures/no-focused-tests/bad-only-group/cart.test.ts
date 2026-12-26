import { describe, expect, it } from "vitest";

describe.only("sums", () => {
  it("adds", () => {
    expect(1 + 1).toBe(2);
  });

  it("subtracts", () => {
    expect(2 - 1).toBe(1);
  });
});

it("multiplies", () => {
  expect(2 * 2).toBe(4);
});
