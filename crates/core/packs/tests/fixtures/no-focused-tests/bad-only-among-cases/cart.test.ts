import { expect, it } from "vitest";

it.only.each([1, 2])("adds %d", (n) => {
  expect(n + 1).toBeGreaterThan(n);
});
