const assert = require("node:assert");
const { add, load } = require("./cart");

test("refuses a string", () => {
  assert.throws(() => add("a"), /number/);
});

test("refuses a file that is not there", async () => {
  await assert.rejects(load("none"));
});

test("starts empty", () => {
  assert.isTrue(add().empty);
});
