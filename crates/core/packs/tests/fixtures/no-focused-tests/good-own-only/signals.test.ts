import { expect, it } from "vitest";

function test(name: string, f: () => void) {
  it(`${name} (fast)`, f);
}

test.only = (name: string, f: () => void) => {
  it.only(`${name} (fast)`, f);
};

test("adds", () => {
  expect(1 + 1).toBe(2);
});
