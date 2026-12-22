import { infer, parse } from "./client";

test("the result has the type of the schema", () => {
  type Actual = infer<typeof parse>;
  type Holds = Expect<Equal<Actual, { id: number }>>;
});

test("a wrong argument does not compile", () => {
  // @ts-expect-error it takes a string
  parse(1);
});
