import { expect, it } from "vitest";
import { add } from "./cart";

it.each([1, 2])("adds %d", (n) => {
  expect(add(n)).toBe(n);
});
